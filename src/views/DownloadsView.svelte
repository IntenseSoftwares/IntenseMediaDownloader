<script lang="ts">
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import {
    categoryLabel,
    formatBytes,
    formatTimeShort,
    operationLabel,
    sourceLabel,
    statusLabel,
  } from '../lib/format';
  import type { ActivityJob } from '../lib/types';

  interface Props {
    activities: ActivityJob[];
    onReviewActivity: (item: ActivityJob) => void;
    onRefresh: () => void;
    onStartTutorial?: () => void;
  }

  let { activities, onReviewActivity, onRefresh, onStartTutorial }: Props = $props();

  let search = $state('');
  let categoryFilter = $state('all');
  let statusFilter = $state('all');
  let providerFilter = $state('all');
  let operationFilter = $state('all');
  let dateFilter = $state('all');
  let selectedIds = $state<Set<string>>(new Set());
  let selectedItem = $state<ActivityJob | null>(null);
  let feedback = $state('');
  let confirmAction = $state<{
    title: string;
    message: string;
    detail: string;
    confirmLabel: string;
    run: () => Promise<void>;
  } | null>(null);

  let availableProviders = $derived.by(() => {
    const map = new Map<string, string>();
    const defaults: [string, string][] = [
      ['spotify', 'Spotify'],
      ['youtube', 'YouTube'],
      ['youtube_music', 'YouTube Music'],
      ['instagram', 'Instagram'],
      ['threads', 'Threads'],
      ['facebook', 'Facebook'],
      ['direct', 'Direct HTTP'],
      ['hls', 'HLS / M3U8'],
      ['local', 'Local File'],
    ];
    for (const [k, v] of defaults) map.set(k, v);
    for (const a of activities) {
      if (a.provider && !map.has(a.provider)) {
        map.set(a.provider, a.provider_label || a.provider);
      }
    }
    return Array.from(map.entries());
  });

  let filtered = $derived.by(() => {
    const q = search.trim().toLowerCase();
    const now = Date.now();
    return activities.filter((a) => {
      if (categoryFilter !== 'all' && a.media_category !== categoryFilter) return false;
      if (statusFilter !== 'all') {
        if (statusFilter === 'awaiting_authorization') {
          if (a.status !== 'awaiting_authorization' && a.status !== 'awaiting_review') return false;
        } else if (a.status !== statusFilter) {
          return false;
        }
      }
      if (providerFilter !== 'all' && a.provider !== providerFilter) return false;
      if (operationFilter !== 'all' && a.operation !== operationFilter) return false;
      if (dateFilter !== 'all') {
        const ts = new Date(a.updated_at).getTime();
        if (Number.isFinite(ts)) {
          const ageDays = (now - ts) / (1000 * 60 * 60 * 24);
          if (dateFilter === 'today' && ageDays > 1) return false;
          if (dateFilter === '7d' && ageDays > 7) return false;
          if (dateFilter === '30d' && ageDays > 30) return false;
        }
      }
      if (q) {
        const hay = `${a.title} ${a.subtitle} ${a.provider_label} ${a.collection_name ?? ''} ${a.original_url} ${a.media_category} ${a.source}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  });

  let activeCount = $derived(activities.filter((a) => a.status === 'downloading' || a.status === 'converting').length);
  let readyCount = $derived(activities.filter((a) => a.status === 'ready').length);
  let pendingCount = $derived(activities.filter((a) => a.status === 'pending').length);
  let reviewCount = $derived(
    activities.filter((a) => a.status === 'awaiting_review' || a.status === 'awaiting_authorization').length,
  );
  let completedCount = $derived(
    activities.filter((a) => a.status === 'completed' || a.status === 'skipped').length,
  );
  let failedCount = $derived(activities.filter((a) => a.status === 'failed').length);
  let cancelledCount = $derived(activities.filter((a) => a.status === 'cancelled').length);

  let selectableFiltered = $derived(filtered.filter((a) => a.can_remove));
  let allSelected = $derived(
    selectableFiltered.length > 0 && selectableFiltered.every((a) => selectedIds.has(a.id)),
  );
  let selectedRemovable = $derived(
    Array.from(selectedIds).filter((id) => activities.find((a) => a.id === id)?.can_remove),
  );
  let selectedRetryable = $derived(
    Array.from(selectedIds).filter((id) => activities.find((a) => a.id === id)?.can_retry),
  );

  function categoryIcon(cat: string): string {
    switch (cat) {
      case 'music': return 'audio';
      case 'video': return 'video';
      case 'image': return 'image';
      case 'document': return 'doc';
      case 'archive': return 'archive';
      default: return 'other_file';
    }
  }

  function statusBadgeClass(st: string): string {
    switch (st) {
      case 'completed':
      case 'skipped':
        return 'badge-ok';
      case 'failed':
        return 'badge-err';
      case 'downloading':
      case 'converting':
        return 'badge-info';
      case 'ready':
        return 'badge-accent';
      default:
        return 'badge-warn';
    }
  }

  function toggleOne(id: string) {
    const next = new Set(selectedIds);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    selectedIds = next;
  }

  function toggleAll(checked: boolean) {
    selectedIds = checked ? new Set(selectableFiltered.map((a) => a.id)) : new Set();
  }

  async function retrySelected() {
    if (selectedRetryable.length === 0) return;
    const n = await api.activityRetryBulk(selectedRetryable);
    selectedIds = new Set();
    feedback = `Retried ${n} selected item(s).`;
    onRefresh();
  }

  function askClearByStatus(label: string, statuses: string[], count: number) {
    if (count === 0) return;
    confirmAction = {
      title: `Clear ${label}`,
      message: `Clear ${count} ${label.toLowerCase()} record(s) from the unified queue?`,
      detail: 'Only database queue records are removed. Downloaded and converted files on disk are NOT deleted. Active jobs are skipped.',
      confirmLabel: `Clear ${count} entries`,
      run: async () => {
        const n = await api.activityClearByStatus(statuses);
        selectedIds = new Set();
        feedback = `Removed ${n} record(s) from queue.`;
        onRefresh();
      },
    };
  }

  function askRemoveSelected() {
    const ids = selectedRemovable;
    if (ids.length === 0) return;
    confirmAction = {
      title: 'Remove Selected Entries',
      message: `Remove ${ids.length} selected entry(s) from the queue?`,
      detail: 'This removes queue records only and does NOT delete files on disk.',
      confirmLabel: `Remove ${ids.length}`,
      run: async () => {
        const n = await api.activityRemoveBulk(ids);
        selectedIds = new Set();
        feedback = `Removed ${n} queue record(s).`;
        onRefresh();
      },
    };
  }

  function askRemoveSingle(item: ActivityJob) {
    confirmAction = {
      title: 'Remove Entry',
      message: `Remove "${item.title}" from the queue?`,
      detail: 'Removing this entry does NOT delete any file from disk.',
      confirmLabel: 'Remove',
      run: async () => {
        await api.activityRemove(item.id);
        const next = new Set(selectedIds);
        next.delete(item.id);
        selectedIds = next;
        feedback = `Removed "${item.title}".`;
        onRefresh();
      },
    };
  }

  function askDeleteDiskFile(item: ActivityJob) {
    if (!item.output_path) return;
    confirmAction = {
      title: 'Delete File from Disk',
      message: `Permanently delete this file from disk?\n${item.output_path}`,
      detail: 'Warning: This deletes the actual file on your computer. It cannot be undone.',
      confirmLabel: 'Delete File',
      run: async () => {
        const deleted = await api.activityDeleteFile(item.id);
        feedback = deleted ? `Deleted file for "${item.title}".` : 'File was not found on disk.';
        selectedItem = null;
        onRefresh();
      },
    };
  }

  async function copyUrl(item: ActivityJob) {
    if (!item.original_url) return;
    try {
      await api.writeClipboardText(item.original_url);
      feedback = 'Copied source URL.';
    } catch (e) {
      feedback = `Could not copy URL: ${e}`;
    }
  }

  async function runAction(fn: () => Promise<void>, errPrefix: string) {
    try {
      await fn();
      onRefresh();
    } catch (e) {
      feedback = `${errPrefix}: ${e}`;
    }
  }
</script>

<div class="page-header" data-tour="downloads-header">
  <div>
    <h1 class="page-title">Downloads</h1>
    <p class="page-subtitle">
      Unified queue · {activities.length} item(s) · {activeCount} active{#if readyCount > 0} · {readyCount} ready{/if} · {pendingCount} pending{#if reviewCount > 0} · {reviewCount} awaiting approval{/if}
    </p>
  </div>
  <div class="row-wrap" data-tour="downloads-global-actions">
    {#if onStartTutorial}
      <button class="btn btn-ghost btn-sm" onclick={onStartTutorial} title="Open Downloads tutorial">
        <Icon name="help" size={14} /> Tutorial
      </button>
    {/if}
    <button class="btn" onclick={() => runAction(() => api.activityPauseAll(), 'Pause all failed')} disabled={activeCount === 0 && readyCount === 0 && pendingCount === 0}>
      <Icon name="pause" size={14} /> Pause All
    </button>
    <button class="btn btn-danger" onclick={() => runAction(() => api.activityCancelAll(), 'Cancel all failed')} disabled={activeCount === 0 && readyCount === 0 && pendingCount === 0}>
      <Icon name="x" size={14} /> Cancel All
    </button>
    <button class="btn" onclick={onRefresh}><Icon name="refresh" size={14} /> Refresh</button>
  </div>
</div>

<div class="page-body">
  {#if feedback}
    <div class="notice notice-info" style="justify-content: space-between;">
      <span>{feedback}</span>
      <button class="btn btn-ghost btn-sm" onclick={() => (feedback = '')}><Icon name="x" size={12} /></button>
    </div>
  {/if}

  <div class="row-wrap" style="justify-content: space-between;" data-tour="downloads-filters">
    <div class="row-wrap">
      <input class="input" style="width: 220px;" bind:value={search} placeholder="Search all downloads…" />
      <select class="select" style="width: 138px;" bind:value={categoryFilter} aria-label="Filter by category">
        <option value="all">All sources</option>
        <option value="music">Music</option>
        <option value="video">Video</option>
        <option value="image">Images</option>
        <option value="document">Documents</option>
        <option value="archive">Archives</option>
        <option value="other">Other files</option>
      </select>
      <select class="select" style="width: 162px;" bind:value={statusFilter} aria-label="Filter by status">
        <option value="all">All statuses</option>
        <option value="downloading">Downloading</option>
        <option value="converting">Converting</option>
        <option value="pending">Pending</option>
        <option value="ready">Ready</option>
        <option value="paused">Paused</option>
        <option value="awaiting_authorization">Awaiting authorization</option>
        <option value="completed">Completed</option>
        <option value="skipped">Skipped</option>
        <option value="failed">Failed</option>
        <option value="cancelled">Cancelled</option>
      </select>
      <select class="select" style="width: 145px;" bind:value={providerFilter} aria-label="Filter by provider">
        <option value="all">All providers</option>
        {#each availableProviders as [key, label]}
          <option value={key}>{label}</option>
        {/each}
      </select>
      <select class="select" style="width: 152px;" bind:value={operationFilter} aria-label="Filter by operation">
        <option value="all">All operations</option>
        <option value="download">Download</option>
        <option value="convert">Convert</option>
        <option value="download_convert">Download + Convert</option>
      </select>
      <select class="select" style="width: 122px;" bind:value={dateFilter} aria-label="Filter by date">
        <option value="all">All dates</option>
        <option value="today">Today</option>
        <option value="7d">Last 7 days</option>
        <option value="30d">Last 30 days</option>
      </select>
    </div>

    <div class="row-wrap" data-tour="downloads-clear-actions">
      {#if pendingCount > 0}
        <button class="btn btn-sm" onclick={() => askClearByStatus('Pending', ['pending'], pendingCount)}>
          Clear Pending ({pendingCount})
        </button>
      {/if}
      {#if completedCount > 0}
        <button class="btn btn-sm" onclick={() => askClearByStatus('Completed', ['completed', 'skipped'], completedCount)}>
          Clear Completed ({completedCount})
        </button>
      {/if}
      {#if cancelledCount > 0}
        <button class="btn btn-sm" onclick={() => askClearByStatus('Cancelled', ['cancelled'], cancelledCount)}>
          Clear Cancelled ({cancelledCount})
        </button>
      {/if}
      {#if failedCount > 0}
        <button class="btn btn-sm" onclick={() => askClearByStatus('Failed', ['failed'], failedCount)}>
          Clear Failed ({failedCount})
        </button>
      {/if}
    </div>
  </div>

  {#if selectedRemovable.length > 0 || selectedRetryable.length > 0}
    <div class="bulk-bar">
      <span style="font-weight: 500;">{selectedIds.size} selected</span>
      <div class="row">
        <button class="btn btn-sm" onclick={() => (selectedIds = new Set())}>Clear Selection</button>
        {#if selectedRetryable.length > 0}
          <button class="btn btn-primary btn-sm" onclick={retrySelected}>
            Retry Selected ({selectedRetryable.length})
          </button>
        {/if}
        {#if selectedRemovable.length > 0}
          <button class="btn btn-danger btn-sm" onclick={askRemoveSelected}>
            <Icon name="trash" size={13} /> Remove Selected ({selectedRemovable.length})
          </button>
        {/if}
      </div>
    </div>
  {/if}

  {#if filtered.length === 0}
    <div class="empty-state">
      <h3>No downloads match this view</h3>
      <p>Jobs from Music &amp; Video, Bulk Import, Social Media, Universal Downloader, M3U8 &amp; Direct, and Local Conversions all appear here automatically.</p>
    </div>
  {:else}
    <div class="table-wrap">
      <table class="data-table">
        <thead>
          <tr>
            <th style="width: 32px;">
              <input
                class="row-check"
                type="checkbox"
                checked={allSelected}
                disabled={selectableFiltered.length === 0}
                onchange={(e) => toggleAll((e.currentTarget as HTMLInputElement).checked)}
                aria-label="Select all removable downloads"
              />
            </th>
            <th>Item</th>
            <th>Category</th>
            <th>Provider</th>
            <th>Operation</th>
            <th>Progress</th>
            <th>Speed / ETA</th>
            <th>Status</th>
            <th>Actions</th>
          </tr>
        </thead>
        <tbody>
          {#each filtered as item (item.id)}
            {@const isActive = item.status === 'downloading' || item.status === 'converting'}
            <tr class:selected={selectedIds.has(item.id)}>
              <td>
                <input
                  class="row-check"
                  type="checkbox"
                  checked={selectedIds.has(item.id)}
                  disabled={!item.can_remove}
                  title={!item.can_remove ? 'Cancel active job before removing' : 'Select entry'}
                  onchange={() => toggleOne(item.id)}
                />
              </td>
              <td class="cell-truncate" style="max-width: 280px;" title={item.title}>
                <div class="row" style="gap: 8px;">
                  {#if item.thumbnail_url}
                    <img class="activity-thumb" src={item.thumbnail_url} alt="" loading="lazy" />
                  {:else}
                    <span class="activity-icon" aria-hidden="true">
                      <Icon name={categoryIcon(item.media_category)} size={15} />
                    </span>
                  {/if}
                  <div style="min-width: 0;">
                    <div style="font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">
                      {item.title}
                    </div>
                    <div class="row" style="gap: 5px; margin-top: 1px;">
                      <span class="muted" style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 11px;">
                        {item.subtitle || item.description || sourceLabel(item.source)}
                      </span>
                      {#if item.source_kind === 'ytm_atv' || item.source_kind === 'spotify_matched_atv'}
                        <span class="badge badge-ok" style="font-size: 10px; padding: 1px 5px;">ATV</span>
                      {:else if item.is_fallback_source}
                        <span class="badge badge-warn" style="font-size: 10px; padding: 1px 5px;">Fallback</span>
                      {/if}
                    </div>
                  </div>
                </div>
              </td>
              <td><span class="badge">{categoryLabel(item.media_category)}</span></td>
              <td><span class="badge">{item.provider_label}</span></td>
              <td class="muted" style="white-space: nowrap; font-size: 12px;">
                {operationLabel(item.operation)}
                {#if item.input_format && item.output_format && item.input_format !== item.output_format && item.operation !== 'download'}
                  <div style="font-size: 10.5px;">{item.input_format.toUpperCase()} → {item.output_format.toUpperCase()}</div>
                {/if}
              </td>
              <td style="width: 138px;">
                <div class="progress">
                  <div
                    class="progress-fill {isActive ? 'active-sheen' : item.status === 'completed' || item.status === 'skipped' ? 'ok' : item.status === 'failed' ? 'err' : item.status === 'paused' ? 'warn' : ''}"
                    style="width: {item.status === 'converting' && item.progress_percent === 0 ? 100 : item.progress_percent}%"
                  ></div>
                </div>
                <div class="muted" style="font-size: 11px; margin-top: 2px;">
                  {#if item.status === 'converting' && item.progress_percent === 0}
                    {item.stage}
                  {:else}
                    {Math.round(item.progress_percent)}% · {item.stage}
                  {/if}
                </div>
              </td>
              <td class="muted" style="white-space: nowrap;">
                {#if item.speed_text}
                  {item.speed_text}{#if item.eta_text} · {item.eta_text}{/if}
                {:else if item.total_bytes}
                  {formatBytes(item.total_bytes)}
                {:else}
                  —
                {/if}
              </td>
              <td>
                <span class="badge {statusBadgeClass(item.status)}">{statusLabel(item.status)}</span>
              </td>
              <td>
                <div class="row" style="gap: 3px;">
                  {#if item.can_pause}
                    <button class="btn btn-ghost btn-sm" title="Pause" onclick={() => runAction(() => api.activityPause(item.id), 'Pause failed')}>
                      <Icon name="pause" size={13} />
                    </button>
                  {/if}
                  {#if item.can_resume}
                    <button class="btn btn-sm" onclick={() => runAction(() => api.activityResume(item.id), 'Resume failed')}>Resume</button>
                  {/if}
                  {#if item.can_cancel}
                    <button class="btn btn-ghost btn-sm" title="Cancel" onclick={() => runAction(() => api.activityCancel(item.id), 'Cancel failed')}>
                      <Icon name="x" size={13} />
                    </button>
                  {/if}
                  {#if item.can_retry}
                    <button class="btn btn-sm" onclick={() => runAction(() => api.activityRetry(item.id), 'Retry failed')}>Retry</button>
                  {/if}
                  {#if item.can_review && (item.status === 'awaiting_review' || item.status === 'awaiting_authorization')}
                    <button class="btn btn-primary btn-sm" onclick={() => onReviewActivity(item)}>Review</button>
                  {/if}
                  {#if item.can_open_file && item.output_path}
                    <button class="btn btn-ghost btn-sm" title="Open File" onclick={() => item.output_path && api.openFolder(item.output_path)}>
                      <Icon name="external" size={13} />
                    </button>
                  {/if}
                  {#if item.can_open_folder && (item.output_path || item.destination_dir)}
                    <button class="btn btn-ghost btn-sm" title="Open Folder" onclick={() => api.openFolder(item.output_path || item.destination_dir || '')}>
                      <Icon name="folder" size={13} />
                    </button>
                  {/if}
                  {#if item.original_url}
                    <button class="btn btn-ghost btn-sm" title="Copy Source URL" onclick={() => copyUrl(item)}>
                      <Icon name="copy" size={13} />
                    </button>
                  {/if}
                  <button class="btn btn-ghost btn-sm" title="View Details" onclick={() => (selectedItem = item)}>Info</button>
                  {#if item.can_remove}
                    <button class="btn btn-ghost btn-sm" title="Remove from queue (keeps file on disk)" onclick={() => askRemoveSingle(item)}>
                      <Icon name="trash" size={13} />
                    </button>
                  {/if}
                </div>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</div>

{#if selectedItem}
  <div class="modal-backdrop" role="dialog" aria-modal="true" aria-label="Activity Details">
    <div class="modal" style="width: min(640px, 100%);">
      <div class="modal-header">
        <h2>{selectedItem.title}</h2>
        <button class="btn btn-ghost btn-sm" onclick={() => (selectedItem = null)}><Icon name="x" /></button>
      </div>
      <div class="modal-body">
        <div class="grid-2">
          <div><span class="field-label">Status</span><div>{statusLabel(selectedItem.status)} ({selectedItem.stage})</div></div>
          <div><span class="field-label">Subsystem / Provider</span><div>{sourceLabel(selectedItem.source)} · {selectedItem.provider_label}</div></div>
          <div><span class="field-label">Category / Operation</span><div>{categoryLabel(selectedItem.media_category)} · {operationLabel(selectedItem.operation)}</div></div>
          <div><span class="field-label">Formats</span><div>{selectedItem.input_format?.toUpperCase() || '—'} → {selectedItem.output_format?.toUpperCase() || '—'}</div></div>
          <div><span class="field-label">Size</span><div>{selectedItem.total_bytes ? formatBytes(selectedItem.total_bytes) : selectedItem.downloaded_bytes ? formatBytes(selectedItem.downloaded_bytes) : '—'}</div></div>
          <div><span class="field-label">Updated</span><div>{formatTimeShort(selectedItem.updated_at)}</div></div>
          {#if selectedItem.tool_used}
            <div><span class="field-label">Engine / Tool</span><div>{selectedItem.tool_used}</div></div>
          {/if}
          <div><span class="field-label">Retries Used</span><div>{selectedItem.retries_used}</div></div>
        </div>
        {#if selectedItem.mode_note}
          <div class="notice notice-info">{selectedItem.mode_note}</div>
        {/if}
        {#if selectedItem.selection_note}
          <div class="notice notice-info">{selectedItem.selection_note}</div>
        {/if}
        {#if selectedItem.warnings.length > 0}
          <div class="notice notice-warn">
            <div>
              {#each selectedItem.warnings as w}
                <div>{w}</div>
              {/each}
            </div>
          </div>
        {/if}
        {#if selectedItem.error_message}
          <div class="notice notice-err">{selectedItem.error_message}</div>
        {/if}
        <div class="field">
          <span class="field-label">Output Path / Destination</span>
          <div class="mono muted" style="word-break: break-all;">{selectedItem.output_path || selectedItem.destination_dir || '—'}</div>
        </div>
        {#if selectedItem.original_url}
          <div class="field">
            <span class="field-label">Source URL</span>
            <div class="mono muted" style="word-break: break-all;">{selectedItem.original_url}</div>
          </div>
        {/if}
      </div>
      <div class="modal-footer" style="justify-content: space-between;">
        <div>
          {#if selectedItem.can_delete_file && selectedItem.output_path}
            <button class="btn btn-danger btn-sm" onclick={() => selectedItem && askDeleteDiskFile(selectedItem)}>
              Delete File from Disk…
            </button>
          {/if}
        </div>
        <button class="btn" onclick={() => (selectedItem = null)}>Close</button>
      </div>
    </div>
  </div>
{/if}

{#if confirmAction}
  <ConfirmDialog
    title={confirmAction.title}
    message={confirmAction.message}
    detail={confirmAction.detail}
    confirmLabel={confirmAction.confirmLabel}
    danger={true}
    onCancel={() => (confirmAction = null)}
    onConfirm={async () => {
      const fn = confirmAction?.run;
      confirmAction = null;
      if (fn) await fn();
    }}
  />
{/if}
