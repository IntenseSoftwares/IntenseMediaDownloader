<script lang="ts">
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import {
    categoryLabel,
    formatBytes,
    formatTimeShort,
    operationLabel,
    providerLabel,
    sourceLabel,
    statusLabel,
  } from '../lib/format';
  import type {
    ActivityJob,
    BulkImportRecord,
    SessionManifest,
    SocialBatchRecord,
  } from '../lib/types';

  interface Props {
    historyItems: ActivityJob[];
    sessions: SessionManifest[];
    socialBatches: SocialBatchRecord[];
    bulkImports: BulkImportRecord[];
    onOpenSession: (ses: SessionManifest) => void;
    onRefresh: () => void;
    onStartTutorial?: () => void;
  }

  let {
    historyItems,
    sessions,
    socialBatches,
    bulkImports,
    onOpenSession,
    onRefresh,
    onStartTutorial,
  }: Props = $props();

  let activeTab = $state<'records' | 'batches'>('records');
  let search = $state('');
  let providerFilter = $state('all');
  let categoryFilter = $state('all');
  let operationFilter = $state('all');
  let statusFilter = $state('all');
  let dateFilter = $state('all');
  let selectedIds = $state<Set<string>>(new Set());
  let selectedItem = $state<ActivityJob | null>(null);
  let feedback = $state('');
  let confirmAction = $state<{
    title: string;
    message: string;
    detail?: string;
    confirmLabel: string;
    run: () => Promise<void>;
  } | null>(null);

  let availableProviders = $derived.by(() => {
    const map = new Map<string, string>();
    for (const [k, v] of [
      ['spotify', 'Spotify'],
      ['youtube', 'YouTube'],
      ['youtube_music', 'YouTube Music'],
      ['instagram', 'Instagram'],
      ['threads', 'Threads'],
      ['facebook', 'Facebook'],
      ['direct', 'Direct HTTP'],
      ['hls', 'HLS / M3U8'],
      ['local', 'Local File'],
    ] as [string, string][]) {
      map.set(k, v);
    }
    for (const h of historyItems) {
      if (h.provider && !map.has(h.provider)) {
        map.set(h.provider, h.provider_label || h.provider);
      }
    }
    return Array.from(map.entries());
  });

  let filtered = $derived.by(() => {
    const q = search.trim().toLowerCase();
    const now = Date.now();
    return historyItems.filter((h) => {
      if (providerFilter !== 'all' && h.provider !== providerFilter) return false;
      if (categoryFilter !== 'all' && h.media_category !== categoryFilter) return false;
      if (operationFilter !== 'all' && h.operation !== operationFilter) return false;
      if (statusFilter !== 'all' && h.status !== statusFilter) return false;
      if (dateFilter !== 'all') {
        const ts = new Date(h.completed_at || h.updated_at).getTime();
        if (Number.isFinite(ts)) {
          const ageDays = (now - ts) / (1000 * 60 * 60 * 24);
          if (dateFilter === 'today' && ageDays > 1) return false;
          if (dateFilter === '7d' && ageDays > 7) return false;
          if (dateFilter === '30d' && ageDays > 30) return false;
        }
      }
      if (q) {
        const hay = `${h.title} ${h.subtitle} ${h.provider_label} ${h.output_path ?? ''} ${h.original_url} ${h.media_category}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  });

  let allSelected = $derived(filtered.length > 0 && filtered.every((h) => selectedIds.has(h.id)));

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

  function toggleOne(id: string) {
    const next = new Set(selectedIds);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    selectedIds = next;
  }

  function toggleAll(checked: boolean) {
    selectedIds = checked ? new Set(filtered.map((h) => h.id)) : new Set();
  }

  function askDeleteOne(item: ActivityJob) {
    confirmAction = {
      title: 'Delete History Record',
      message: `Remove "${item.title}" from history?`,
      confirmLabel: 'Delete Record',
      run: async () => {
        await api.activityRemove(item.id);
        const next = new Set(selectedIds);
        next.delete(item.id);
        selectedIds = next;
        feedback = `Removed "${item.title}" from history.`;
        onRefresh();
      },
    };
  }

  function askDeleteSelected() {
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    confirmAction = {
      title: 'Delete Selected History',
      message: `Delete ${ids.length} selected history record(s)?`,
      confirmLabel: `Delete ${ids.length}`,
      run: async () => {
        const n = await api.activityRemoveBulk(ids);
        selectedIds = new Set();
        feedback = `Deleted ${n} history record(s). Files on disk were kept untouched.`;
        onRefresh();
      },
    };
  }

  function askClearAll() {
    if (historyItems.length === 0 && sessions.length === 0) return;
    confirmAction = {
      title: 'Clear All History',
      message: `Clear all inactive history records across every provider?`,
      confirmLabel: 'Clear History',
      run: async () => {
        const n = await api.activityClearHistory();
        selectedIds = new Set();
        feedback = `Cleared ${n} history record(s). Downloaded and converted files on disk were kept untouched.`;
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

  async function copyUrl(url: string) {
    if (!url) return;
    try {
      await api.writeClipboardText(url);
      feedback = 'Copied source URL.';
    } catch (e) {
      feedback = `Could not copy URL: ${e}`;
    }
  }
</script>

<div class="page-header">
  <div>
    <h1 class="page-title">History</h1>
    <p class="page-subtitle">
      {historyItems.length} record(s) across all providers · Deleting history never removes files on disk
    </p>
  </div>
  <div class="row">
    {#if onStartTutorial}
      <button class="btn btn-ghost btn-sm" onclick={onStartTutorial} title="Open History tutorial">
        <Icon name="help" size={14} /> Tutorial
      </button>
    {/if}
    {#if historyItems.length > 0 || sessions.length > 0}
      <button class="btn btn-danger" data-tour="history-clear-btn" onclick={askClearAll}>
        <Icon name="trash" size={14} /> Clear History
      </button>
    {/if}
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

  <div class="row-wrap" style="justify-content: space-between;">
    <div class="segmented" role="tablist" aria-label="History view" data-tour="history-tabs">
      <button role="tab" aria-selected={activeTab === 'records'} class:active={activeTab === 'records'} onclick={() => (activeTab = 'records')}>
        All Records ({historyItems.length})
      </button>
      <button role="tab" aria-selected={activeTab === 'batches'} class:active={activeTab === 'batches'} onclick={() => (activeTab = 'batches')}>
        Sessions &amp; Batches ({sessions.length + socialBatches.length + bulkImports.length})
      </button>
    </div>
  </div>

  {#if activeTab === 'records'}
    <div class="row-wrap" data-tour="history-filters">
      <input class="input" style="width: 220px;" bind:value={search} placeholder="Search history…" />
      <select class="select" style="width: 145px;" bind:value={providerFilter} aria-label="Filter by provider">
        <option value="all">All providers</option>
        {#each availableProviders as [key, label]}
          <option value={key}>{label}</option>
        {/each}
      </select>
      <select class="select" style="width: 135px;" bind:value={categoryFilter} aria-label="Filter by category">
        <option value="all">All categories</option>
        <option value="music">Music</option>
        <option value="video">Video</option>
        <option value="image">Images</option>
        <option value="document">Documents</option>
        <option value="archive">Archives</option>
        <option value="other">Other</option>
      </select>
      <select class="select" style="width: 150px;" bind:value={operationFilter} aria-label="Filter by operation">
        <option value="all">All operations</option>
        <option value="download">Download</option>
        <option value="convert">Convert</option>
        <option value="download_convert">Download + Convert</option>
      </select>
      <select class="select" style="width: 132px;" bind:value={statusFilter} aria-label="Filter by result">
        <option value="all">All results</option>
        <option value="completed">Completed</option>
        <option value="skipped">Skipped</option>
        <option value="failed">Failed</option>
        <option value="cancelled">Cancelled</option>
      </select>
      <select class="select" style="width: 122px;" bind:value={dateFilter} aria-label="Filter by date">
        <option value="all">All dates</option>
        <option value="today">Today</option>
        <option value="7d">Last 7 days</option>
        <option value="30d">Last 30 days</option>
      </select>
    </div>

    {#if selectedIds.size > 0}
      <div class="bulk-bar">
        <span style="font-weight: 500;">{selectedIds.size} selected</span>
        <div class="row">
          <button class="btn btn-sm" onclick={() => (selectedIds = new Set())}>Clear Selection</button>
          <button class="btn btn-danger btn-sm" onclick={askDeleteSelected}>
            <Icon name="trash" size={13} /> Delete Selected ({selectedIds.size})
          </button>
        </div>
      </div>
    {/if}

    {#if filtered.length === 0}
      <div class="empty-state">
        <h3>No history records match</h3>
        <p>Completed downloads, social saves, direct files, HLS streams, and conversions are stored locally in SQLite across restarts.</p>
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
                  onchange={(e) => toggleAll((e.currentTarget as HTMLInputElement).checked)}
                  aria-label="Select all history records"
                />
              </th>
              <th>Name</th>
              <th>Category</th>
              <th>Provider</th>
              <th>Operation</th>
              <th>Format</th>
              <th>Completed</th>
              <th>Result</th>
              <th>Actions</th>
            </tr>
          </thead>
          <tbody>
            {#each filtered as item (item.id)}
              <tr class:selected={selectedIds.has(item.id)}>
                <td>
                  <input
                    class="row-check"
                    type="checkbox"
                    checked={selectedIds.has(item.id)}
                    onchange={() => toggleOne(item.id)}
                  />
                </td>
                <td class="cell-truncate" style="max-width: 260px;" title={item.title}>
                  <div class="row" style="gap: 8px;">
                    {#if item.thumbnail_url}
                      <img class="activity-thumb" src={item.thumbnail_url} alt="" loading="lazy" />
                    {:else}
                      <span class="activity-icon" aria-hidden="true">
                        <Icon name={categoryIcon(item.media_category)} size={15} />
                      </span>
                    {/if}
                    <div style="min-width: 0;">
                      <div style="font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">{item.title}</div>
                      <div class="muted" style="font-size: 11px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">
                        {item.subtitle || sourceLabel(item.source)}
                      </div>
                    </div>
                  </div>
                </td>
                <td><span class="badge">{categoryLabel(item.media_category)}</span></td>
                <td><span class="badge">{item.provider_label}</span></td>
                <td class="muted" style="white-space: nowrap;">{operationLabel(item.operation)}</td>
                <td class="muted mono" style="white-space: nowrap; font-size: 11.5px;">
                  {#if item.input_format && item.output_format && item.input_format !== item.output_format}
                    {item.input_format.toUpperCase()} → {item.output_format.toUpperCase()}
                  {:else}
                    {(item.output_format || item.input_format || '—').toUpperCase()}
                  {/if}
                </td>
                <td class="muted" style="white-space: nowrap;">{formatTimeShort(item.completed_at || item.updated_at)}</td>
                <td>
                  <span class="badge {item.status === 'completed' || item.status === 'skipped' ? 'badge-ok' : item.status === 'failed' ? 'badge-err' : 'badge-warn'}">
                    {statusLabel(item.status)}
                  </span>
                </td>
                <td>
                  <div class="row" style="gap: 3px;">
                    {#if item.output_path || item.destination_dir}
                      <button class="btn btn-ghost btn-sm" title="Open Folder" onclick={() => api.openFolder(item.output_path || item.destination_dir || '')}>
                        <Icon name="folder" size={13} />
                      </button>
                    {/if}
                    {#if item.original_url}
                      <button class="btn btn-ghost btn-sm" title="Copy Source URL" onclick={() => copyUrl(item.original_url)}>
                        <Icon name="copy" size={13} />
                      </button>
                    {/if}
                    <button class="btn btn-ghost btn-sm" title="View Details" onclick={() => (selectedItem = item)}>Info</button>
                    <button class="btn btn-ghost btn-sm" title="Delete record (keeps files on disk)" onclick={() => askDeleteOne(item)}>
                      <Icon name="trash" size={13} />
                    </button>
                  </div>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  {:else}
    <!-- Grouped sessions, social batches, and bulk import batches -->
    <section class="panel">
      <div class="section-head"><h2 class="section-title">Music &amp; Video Sessions ({sessions.length})</h2></div>
      {#if sessions.length === 0}
        <div class="muted">No saved Music &amp; Video sessions yet.</div>
      {:else}
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr><th>Collection</th><th>Provider</th><th>Mode</th><th>Items</th><th>Status</th><th>Updated</th><th>Actions</th></tr>
            </thead>
            <tbody>
              {#each sessions as ses (ses.session_id)}
                <tr>
                  <td class="cell-truncate" style="font-weight: 500;">{ses.collection.name}</td>
                  <td><span class="badge">{providerLabel(ses.collection.source_provider)}</span></td>
                  <td><span class="badge">{(ses.media_mode || 'audio').toUpperCase()}</span></td>
                  <td class="muted">{ses.jobs.length}</td>
                  <td><span class="badge {ses.status === 'completed' ? 'badge-ok' : ses.status.includes('error') ? 'badge-err' : 'badge-warn'}">{statusLabel(ses.status)}</span></td>
                  <td class="muted" style="white-space: nowrap;">{formatTimeShort(ses.updated_at)}</td>
                  <td>
                    <div class="row" style="gap: 4px;">
                      <button class="btn btn-sm" onclick={() => onOpenSession(ses)}>View</button>
                      {#if ses.output_dir}
                        <button class="btn btn-ghost btn-sm" title="Open Folder" onclick={() => api.openFolder(ses.output_dir)}>
                          <Icon name="folder" size={13} />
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
    </section>

    {#if socialBatches.length > 0}
      <section class="panel">
        <div class="section-head"><h2 class="section-title">Social Media Batches ({socialBatches.length})</h2></div>
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr><th>Package</th><th>Strategy</th><th>Items</th><th>Status</th><th>Updated</th><th>Output</th></tr>
            </thead>
            <tbody>
              {#each socialBatches as b (b.batch_id)}
                <tr>
                  <td class="cell-truncate" style="font-weight: 500;">{b.package_name}</td>
                  <td><span class="badge">{statusLabel(b.strategy)}</span></td>
                  <td class="muted">{b.child_job_ids.length}</td>
                  <td><span class="badge {b.status === 'completed' ? 'badge-ok' : b.status === 'failed' ? 'badge-err' : 'badge-warn'}">{statusLabel(b.status)}</span></td>
                  <td class="muted" style="white-space: nowrap;">{formatTimeShort(b.updated_at)}</td>
                  <td>
                    {#if b.combined_output_path || b.destination_dir}
                      <button class="btn btn-ghost btn-sm" onclick={() => api.openFolder(b.combined_output_path || b.destination_dir)}>
                        <Icon name="folder" size={13} />
                      </button>
                    {/if}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </section>
    {/if}

    {#if bulkImports.length > 0}
      <section class="panel">
        <div class="section-head"><h2 class="section-title">Bulk Import Batches ({bulkImports.length})</h2></div>
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr><th>Source</th><th>Found</th><th>Queued</th><th>Completed</th><th>Failed</th><th>Updated</th></tr>
            </thead>
            <tbody>
              {#each bulkImports as bi (bi.import_id)}
                <tr>
                  <td class="cell-truncate" style="font-weight: 500;">{bi.chat_title || bi.source_label}</td>
                  <td>{bi.total_found}</td>
                  <td>{bi.accepted_count}</td>
                  <td><span class="badge {bi.completed_count > 0 ? 'badge-ok' : ''}">{bi.completed_count}</span></td>
                  <td><span class="badge {bi.failed_count > 0 ? 'badge-err' : ''}">{bi.failed_count}</span></td>
                  <td class="muted" style="white-space: nowrap;">{formatTimeShort(bi.updated_at)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </section>
    {/if}
  {/if}
</div>

{#if selectedItem}
  <div class="modal-backdrop" role="dialog" aria-modal="true" aria-label="History Record Details">
    <div class="modal" style="width: min(620px, 100%);">
      <div class="modal-header">
        <h2>{selectedItem.title}</h2>
        <button class="btn btn-ghost btn-sm" onclick={() => (selectedItem = null)}><Icon name="x" /></button>
      </div>
      <div class="modal-body">
        <div class="grid-2">
          <div><span class="field-label">Result</span><div>{statusLabel(selectedItem.status)}</div></div>
          <div><span class="field-label">Provider</span><div>{selectedItem.provider_label}</div></div>
          <div><span class="field-label">Category / Operation</span><div>{categoryLabel(selectedItem.media_category)} · {operationLabel(selectedItem.operation)}</div></div>
          <div><span class="field-label">Formats</span><div>{selectedItem.input_format?.toUpperCase() || '—'} → {selectedItem.output_format?.toUpperCase() || '—'}</div></div>
          <div><span class="field-label">Completed</span><div>{formatTimeShort(selectedItem.completed_at || selectedItem.updated_at)}</div></div>
          <div><span class="field-label">Size</span><div>{selectedItem.total_bytes ? formatBytes(selectedItem.total_bytes) : '—'}</div></div>
        </div>
        {#if selectedItem.output_path}
          <div class="field">
            <span class="field-label">Output Path</span>
            <div class="mono muted" style="word-break: break-all;">{selectedItem.output_path}</div>
          </div>
        {/if}
        {#if selectedItem.original_url}
          <div class="field">
            <span class="field-label">Original Source</span>
            <div class="mono muted" style="word-break: break-all;">{selectedItem.original_url}</div>
          </div>
        {/if}
        {#if selectedItem.error_message}
          <div class="notice notice-err">{selectedItem.error_message}</div>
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
    detail={confirmAction.detail ?? 'Only database history records are removed. Downloaded and converted files on disk are kept untouched.'}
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
