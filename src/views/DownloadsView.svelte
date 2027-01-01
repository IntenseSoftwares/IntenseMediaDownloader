<script lang="ts">
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import CustomSelect from '../components/CustomSelect.svelte';
  import Icon from '../components/Icon.svelte';
  import VirtualList from '../components/VirtualList.svelte';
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

  type LifecycleTab = 'active' | 'completed' | 'all';

  interface Props {
    activities: ActivityJob[];
    sessions: SessionManifest[];
    socialBatches: SocialBatchRecord[];
    bulkImports: BulkImportRecord[];
    initialTab?: LifecycleTab;
    onOpenSession: (ses: SessionManifest) => void;
    onReviewActivity: (item: ActivityJob) => void;
    onRefresh: () => void;
    onStartTutorial?: () => void;
  }

  let {
    activities,
    sessions,
    socialBatches,
    bulkImports,
    initialTab = 'active',
    onOpenSession,
    onReviewActivity,
    onRefresh,
    onStartTutorial,
  }: Props = $props();

  const ACTIVE_LIFECYCLE_STATUSES = new Set([
    'pending',
    'resolving',
    'awaiting_review',
    'awaiting_authorization',
    'ready',
    'running',
    'downloading',
    'converting',
    'verifying',
    'paused',
  ]);
  const RUNNING_STATUSES = new Set([
    'resolving',
    'running',
    'downloading',
    'converting',
    'verifying',
  ]);
  const COMPLETED_STATUSES = new Set(['completed', 'skipped']);

  let viewTab = $state<LifecycleTab>('active');
  let showBatches = $state(false);
  let lastInitialTab: LifecycleTab | null = null;
  $effect(() => {
    if (initialTab && initialTab !== lastInitialTab) {
      lastInitialTab = initialTab;
      viewTab = initialTab;
      showBatches = false;
    }
  });

  let search = $state('');
  let categoryFilter = $state('all');
  let statusFilter = $state('all');
  let providerFilter = $state('all');
  let operationFilter = $state('all');
  let dateFilter = $state('all');
  let selectedIds = $state<Set<string>>(new Set());
  let selectedItem = $state<ActivityJob | null>(null);
  let brokenThumbs = $state<Set<string>>(new Set());
  let feedback = $state('');

  function markThumbBroken(id: string) {
    if (brokenThumbs.has(id)) return;
    const next = new Set(brokenThumbs);
    next.add(id);
    brokenThumbs = next;
  }
  let confirmAction = $state<{
    title: string;
    message: string;
    detail: string;
    confirmLabel: string;
    run: () => Promise<void>;
  } | null>(null);

  // Normalized provider filter list covering every subsystem in IMD.
  let availableProviders = $derived.by(() => {
    const map = new Map<string, string>([
      ['spotify', 'Spotify'],
      ['youtube_music', 'YouTube Music'],
      ['youtube', 'YouTube'],
      ['instagram', 'Instagram'],
      ['threads', 'Threads'],
      ['facebook', 'Facebook'],
      ['x', 'X'],
      ['generic_web', 'Web Media'],
      ['universal', 'Universal'],
      ['direct', 'Direct'],
      ['m3u8', 'M3U8'],
      ['conversion', 'Conversion'],
    ]);
    for (const a of activities) {
      if (
        a.provider &&
        a.provider !== 'local' &&
        a.provider !== 'hls' &&
        a.source !== 'universal' &&
        !map.has(a.provider)
      ) {
        map.set(a.provider, a.provider_label || a.provider);
      }
    }
    return Array.from(map.entries());
  });

  function matchesProvider(item: ActivityJob, filter: string): boolean {
    if (filter === 'all') return true;
    switch (filter) {
      case 'universal':
        return item.source === 'universal' || item.provider === 'universal';
      case 'direct':
        return item.source === 'direct' || item.provider === 'direct';
      case 'm3u8':
        return item.source === 'm3u8' || item.provider === 'hls' || item.provider === 'm3u8';
      case 'conversion':
        return item.source === 'conversion' || item.provider === 'local' || item.operation === 'convert';
      default:
        return item.provider === filter;
    }
  }

  let activeItems = $derived(activities.filter((a) => ACTIVE_LIFECYCLE_STATUSES.has(a.status)));
  let completedItems = $derived(activities.filter((a) => COMPLETED_STATUSES.has(a.status)));
  let runningCount = $derived(activities.filter((a) => RUNNING_STATUSES.has(a.status)).length);
  let readyCount = $derived(activities.filter((a) => a.status === 'ready').length);
  let pendingCount = $derived(activities.filter((a) => a.status === 'pending').length);
  let reviewCount = $derived(
    activities.filter((a) => a.status === 'awaiting_review' || a.status === 'awaiting_authorization').length,
  );
  let completedCount = $derived(completedItems.length);
  let failedCount = $derived(activities.filter((a) => a.status === 'failed').length);
  let cancelledCount = $derived(activities.filter((a) => a.status === 'cancelled').length);

  let baseItems = $derived(
    viewTab === 'active'
      ? activeItems
      : viewTab === 'completed'
        ? completedItems
        : activities,
  );

  let filtered = $derived.by(() => {
    const q = search.trim().toLowerCase();
    const now = Date.now();
    return baseItems.filter((a) => {
      if (categoryFilter !== 'all' && a.media_category !== categoryFilter) return false;
      if (statusFilter !== 'all') {
        if (statusFilter === 'awaiting_approval') {
          if (a.status !== 'awaiting_authorization' && a.status !== 'awaiting_review') return false;
        } else if (a.status !== statusFilter) {
          return false;
        }
      }
      if (!matchesProvider(a, providerFilter)) return false;
      if (operationFilter !== 'all' && a.operation !== operationFilter) return false;
      if (dateFilter !== 'all') {
        const ts = new Date(viewTab === 'completed' ? (a.completed_at || a.updated_at) : a.updated_at).getTime();
        if (Number.isFinite(ts)) {
          const ageDays = (now - ts) / (1000 * 60 * 60 * 24);
          if (dateFilter === 'today' && ageDays > 1) return false;
          if (dateFilter === '7d' && ageDays > 7) return false;
          if (dateFilter === '30d' && ageDays > 30) return false;
        }
      }
      if (q) {
        const hay = `${a.title} ${a.subtitle} ${a.provider_label} ${a.collection_name ?? ''} ${a.original_url} ${a.output_path ?? ''} ${a.media_category} ${a.source}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  });

  function switchTab(next: LifecycleTab) {
    viewTab = next;
    showBatches = false;
    statusFilter = 'all';
    selectedIds = new Set();
  }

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
      case 'resolving':
      case 'running':
      case 'downloading':
      case 'converting':
      case 'verifying':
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

  function askClearByStatus(label: string, statuses: string[], count: number, detail?: string) {
    if (count === 0) return;
    confirmAction = {
      title: `Clear ${label}`,
      message: `Clear ${count} ${label.toLowerCase()} record(s) from Downloads?`,
      detail:
        detail ??
        'Only database activity records are removed. Downloaded and converted files on disk are NOT deleted. Active running processes are never stopped or removed.',
      confirmLabel: `Clear ${count} record(s)`,
      run: async () => {
        const n = await api.activityClearByStatus(statuses);
        selectedIds = new Set();
        feedback = `Removed ${n} record(s). Files on disk and active processes were untouched.`;
        onRefresh();
      },
    };
  }

  function askClearAllCompleted() {
    if (completedCount === 0) return;
    askClearByStatus(
      'Completed',
      ['completed', 'skipped'],
      completedCount,
      'This removes completed and skipped activity records from the unified Completed view only. Your downloaded and converted files on disk are NOT deleted.',
    );
  }

  function askRemoveSelected() {
    const ids = selectedRemovable;
    if (ids.length === 0) return;
    confirmAction = {
      title: 'Remove Selected Records',
      message: `Remove ${ids.length} selected record(s) from Downloads?`,
      detail: 'Only database activity records are removed. Files on disk are NOT deleted, and running processes are never terminated.',
      confirmLabel: `Remove ${ids.length}`,
      run: async () => {
        const n = await api.activityRemoveBulk(ids);
        selectedIds = new Set();
        feedback = `Removed ${n} record(s). Files on disk were kept untouched.`;
        onRefresh();
      },
    };
  }

  function askRemoveSingle(item: ActivityJob) {
    confirmAction = {
      title: 'Remove Record',
      message: `Remove "${item.title}" from Downloads?`,
      detail: 'Removing this activity record does NOT delete any file from disk.',
      confirmLabel: 'Remove Record',
      run: async () => {
        await api.activityRemove(item.id);
        const next = new Set(selectedIds);
        next.delete(item.id);
        selectedIds = next;
        feedback = `Removed "${item.title}" record. File on disk kept untouched.`;
        onRefresh();
      },
    };
  }

  function askDeleteDiskFile(item: ActivityJob) {
    if (!item.output_path) return;
    confirmAction = {
      title: 'Delete File from Disk',
      message: `Permanently delete this file from disk?\n${item.output_path}`,
      detail: 'Warning: This permanently deletes the actual file on your computer. It cannot be undone.',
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
      Unified activity · {activeItems.length} active/queued{#if runningCount > 0} ({runningCount} running){/if}{#if readyCount > 0} · {readyCount} ready{/if}{#if reviewCount > 0} · {reviewCount} awaiting approval{/if} · {completedCount} completed
    </p>
  </div>
  <div class="row-wrap" data-tour="downloads-global-actions">
    {#if onStartTutorial}
      <button class="btn btn-ghost btn-sm" onclick={onStartTutorial} title="Open Downloads tutorial">
        <Icon name="help" size={14} /> Tutorial
      </button>
    {/if}
    <button
      class="btn"
      onclick={() => runAction(() => api.activityPauseAll(), 'Pause all failed')}
      disabled={runningCount === 0 && readyCount === 0 && pendingCount === 0}
    >
      <Icon name="pause" size={14} /> Pause All
    </button>
    <button
      class="btn btn-danger"
      onclick={() => runAction(() => api.activityCancelAll(), 'Cancel all failed')}
      disabled={runningCount === 0 && readyCount === 0 && pendingCount === 0}
    >
      <Icon name="x" size={14} /> Cancel All
    </button>
    <button class="btn" onclick={onRefresh}><Icon name="refresh" size={14} /> Refresh</button>
  </div>
</div>

<div class="page-body">
  {#if feedback}
    <div class="notice notice-info" style="justify-content: space-between;">
      <span>{feedback}</span>
      <button type="button" class="btn btn-ghost btn-sm" aria-label="Dismiss message" onclick={() => (feedback = '')}><Icon name="x" size={12} /></button>
    </div>
  {/if}

  <!-- Lifecycle view tabs (single unified record model, zero duplicates) -->
  <div class="row-wrap" style="justify-content: space-between;" data-tour="downloads-lifecycle-tabs">
    <div class="row-wrap" style="gap: 8px;">
      <div class="segmented" role="tablist" aria-label="Download lifecycle view">
        <button
          role="tab"
          aria-selected={!showBatches && viewTab === 'active'}
          class:active={!showBatches && viewTab === 'active'}
          onclick={() => switchTab('active')}
        >
          Active ({activeItems.length})
        </button>
        <button
          role="tab"
          aria-selected={!showBatches && viewTab === 'completed'}
          class:active={!showBatches && viewTab === 'completed'}
          onclick={() => switchTab('completed')}
        >
          Completed ({completedCount})
        </button>
        <button
          role="tab"
          aria-selected={!showBatches && viewTab === 'all'}
          class:active={!showBatches && viewTab === 'all'}
          onclick={() => switchTab('all')}
        >
          All ({activities.length})
        </button>
      </div>

      {#if sessions.length + socialBatches.length + bulkImports.length > 0}
        <button
          class="btn btn-sm {showBatches ? 'btn-primary' : ''}"
          onclick={() => (showBatches = !showBatches)}
        >
          <Icon name="folder" size={13} /> Sessions &amp; Batches ({sessions.length + socialBatches.length + bulkImports.length})
        </button>
      {/if}
    </div>

    <div class="row-wrap" data-tour="downloads-clear-actions">
      {#if !showBatches && viewTab === 'active' && pendingCount > 0}
        <button class="btn btn-sm" onclick={() => askClearByStatus('Pending', ['pending'], pendingCount)}>
          Clear Pending ({pendingCount})
        </button>
      {/if}
      {#if !showBatches && (viewTab === 'completed' || viewTab === 'all') && completedCount > 0}
        <button class="btn btn-sm" onclick={askClearAllCompleted}>
          Clear Completed ({completedCount})
        </button>
      {/if}
      {#if !showBatches && viewTab === 'all' && cancelledCount > 0}
        <button class="btn btn-sm" onclick={() => askClearByStatus('Cancelled', ['cancelled'], cancelledCount)}>
          Clear Cancelled ({cancelledCount})
        </button>
      {/if}
      {#if !showBatches && viewTab === 'all' && failedCount > 0}
        <button class="btn btn-sm" onclick={() => askClearByStatus('Failed', ['failed'], failedCount)}>
          Clear Failed ({failedCount})
        </button>
      {/if}
    </div>
  </div>

  {#if showBatches}
    <section class="panel" data-tour="downloads-table-section">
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
                      <button class="btn btn-sm" onclick={() => { showBatches = false; viewTab = 'all'; onOpenSession(ses); }}>View</button>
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
  {:else}
    <!-- Filters -->
    <div class="row-wrap" data-tour="downloads-filters">
      <input class="input" style="width: 210px;" aria-label="Search downloads" bind:value={search} placeholder="Search title, URL, path…" />
      <CustomSelect
        value={categoryFilter}
        width="148px"
        ariaLabel="Filter by media category"
        options={[
          { value: 'all', label: 'All categories' },
          { value: 'music', label: 'Music' },
          { value: 'video', label: 'Video' },
          { value: 'image', label: 'Image' },
          { value: 'document', label: 'Document' },
          { value: 'archive', label: 'Archive' },
          { value: 'other', label: 'Other' },
        ]}
        onChange={(v) => (categoryFilter = v)}
      />
      <CustomSelect
        value={providerFilter}
        width="156px"
        ariaLabel="Filter by provider"
        options={[
          { value: 'all', label: 'All providers' },
          ...availableProviders.map(([key, label]) => ({ value: key, label })),
        ]}
        onChange={(v) => (providerFilter = v)}
      />
      <CustomSelect
        value={statusFilter}
        width="168px"
        ariaLabel="Filter by status"
        options={[
          { value: 'all', label: 'All statuses' },
          ...(viewTab === 'active' || viewTab === 'all'
            ? [
                { value: 'pending', label: 'Pending' },
                { value: 'resolving', label: 'Resolving' },
                { value: 'awaiting_approval', label: 'Awaiting approval' },
                { value: 'ready', label: 'Ready' },
                { value: 'downloading', label: 'Downloading' },
                { value: 'converting', label: 'Converting' },
                { value: 'verifying', label: 'Verifying' },
                { value: 'paused', label: 'Paused' },
              ]
            : []),
          ...(viewTab === 'completed' || viewTab === 'all'
            ? [
                { value: 'completed', label: 'Completed' },
                { value: 'skipped', label: 'Skipped (existing)' },
              ]
            : []),
          ...(viewTab === 'all'
            ? [
                { value: 'failed', label: 'Failed' },
                { value: 'cancelled', label: 'Cancelled' },
              ]
            : []),
        ]}
        onChange={(v) => (statusFilter = v)}
      />
      <CustomSelect
        value={operationFilter}
        width="162px"
        ariaLabel="Filter by operation"
        options={[
          { value: 'all', label: 'All operations' },
          { value: 'download', label: 'Download' },
          { value: 'convert', label: 'Convert' },
          { value: 'download_convert', label: 'Download + Convert' },
        ]}
        onChange={(v) => (operationFilter = v)}
      />
      <CustomSelect
        value={dateFilter}
        width="132px"
        ariaLabel="Filter by date"
        options={[
          { value: 'all', label: 'All dates' },
          { value: 'today', label: 'Today' },
          { value: '7d', label: 'Last 7 days' },
          { value: '30d', label: 'Last 30 days' },
        ]}
        onChange={(v) => (dateFilter = v as typeof dateFilter)}
      />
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

    <div data-tour="downloads-table-section">
      {#if filtered.length === 0}
        <div class="empty-state">
          <h3>
            {#if viewTab === 'active'}
              No active or queued downloads
            {:else if viewTab === 'completed'}
              No completed downloads match
            {:else}
              No activity records match
            {/if}
          </h3>
          <p>
            {#if viewTab === 'active'}
              Jobs automatically move to <strong>Completed</strong> once finished or to <strong>Failed</strong> if an error occurs.
            {:else if viewTab === 'completed'}
              Successfully completed downloads and conversions from every provider appear here automatically. Removing records never deletes files on disk.
            {:else}
              Jobs from Music &amp; Video, Bulk Import, Social Media, Universal Downloader, M3U8 &amp; Direct, and Local Conversions appear here automatically.
            {/if}
          </p>
        </div>
      {:else if filtered.length > 80}
        <div class="table-wrap" aria-label="Virtualized downloads list">
          <div class="row" style="justify-content: space-between; padding: 8px 12px; border-bottom: 1px solid var(--border); background: var(--bg-subtle);">
            <div class="row" style="gap: 8px;">
              <input
                class="row-check"
                type="checkbox"
                checked={allSelected}
                disabled={selectableFiltered.length === 0}
                onchange={(e) => toggleAll((e.currentTarget as HTMLInputElement).checked)}
                aria-label="Select all removable records"
              />
              <span class="muted" style="font-size: 12px;">Showing {filtered.length.toLocaleString()} items (virtualized for smooth scrolling)</span>
            </div>
          </div>
          <VirtualList
            items={filtered}
            itemHeight={58}
            height="min(62vh, 560px)"
            getKey={(it) => it.id}
            ariaLabel="Downloads queue"
          >
            {#snippet row(item)}
              <div
                class="row"
                style="gap: 10px; padding: 8px 12px; border-bottom: 1px solid var(--border); align-items: center; {selectedIds.has(item.id) ? 'background: var(--selection-bg);' : ''}"
              >
                <input
                  class="row-check"
                  type="checkbox"
                  checked={selectedIds.has(item.id)}
                  disabled={!item.can_remove}
                  onchange={() => toggleOne(item.id)}
                  aria-label="Select {item.title}"
                />
                <div style="flex: 2; min-width: 0;">
                  <div style="font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">{item.title}</div>
                  <div class="muted" style="font-size: 11px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">
                    {item.subtitle || item.description || sourceLabel(item.source)} · {item.provider_label}
                  </div>
                </div>
                <div style="width: 130px; flex-shrink: 0;">
                  <div class="progress">
                    <div
                      class="progress-fill {RUNNING_STATUSES.has(item.status) ? 'active-sheen' : item.status === 'completed' || item.status === 'skipped' ? 'ok' : item.status === 'failed' ? 'err' : item.status === 'paused' ? 'warn' : ''}"
                      style="width: {item.progress_percent}%"
                    ></div>
                  </div>
                  <div class="muted" style="font-size: 10.5px; margin-top: 2px;">{Math.round(item.progress_percent)}% · {item.stage}</div>
                </div>
                <div class="muted mono" style="width: 110px; font-size: 11px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;">
                  {item.speed_text || (item.status === 'downloading' ? 'Calculating…' : item.status === 'resolving' || item.status === 'converting' || item.status === 'verifying' ? 'Preparing…' : item.total_bytes ? formatBytes(item.total_bytes) : '—')}
                </div>
                <span class="badge {statusBadgeClass(item.status)}" style="flex-shrink: 0;">{statusLabel(item.status)}</span>
                <div class="row" style="gap: 3px; flex-shrink: 0;">
                  {#if item.can_retry}
                    <button type="button" class="btn btn-sm" onclick={() => runAction(() => api.activityRetry(item.id), 'Retry failed')}>Retry</button>
                  {/if}
                  <button type="button" class="btn btn-ghost btn-sm" onclick={() => (selectedItem = item)}>Info</button>
                </div>
              </div>
            {/snippet}
          </VirtualList>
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
                    aria-label="Select all removable records"
                  />
                </th>
                <th>Item</th>
                <th>Category</th>
                <th>Provider</th>
                <th>Operation</th>
                <th>{viewTab === 'completed' ? 'Completed' : 'Progress'}</th>
                <th>{viewTab === 'completed' ? 'Size' : 'Speed / ETA'}</th>
                <th>Status</th>
                <th>Actions</th>
              </tr>
            </thead>
            <tbody>
              {#each filtered as item (item.id)}
                {@const isRunning = RUNNING_STATUSES.has(item.status)}
                <tr class:selected={selectedIds.has(item.id)}>
                  <td>
                    <input
                      class="row-check"
                      type="checkbox"
                      checked={selectedIds.has(item.id)}
                      disabled={!item.can_remove}
                      title={!item.can_remove ? 'Cancel active job before removing record' : 'Select record'}
                      onchange={() => toggleOne(item.id)}
                    />
                  </td>
                  <td class="cell-truncate" style="max-width: 280px;" title={item.title}>
                    <div class="row" style="gap: 8px;">
                      {#if item.thumbnail_url && !brokenThumbs.has(item.id)}
                        <img
                          class="activity-thumb"
                          src={item.thumbnail_url}
                          alt=""
                          loading="lazy"
                          onerror={() => markThumbBroken(item.id)}
                        />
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
                          {#if item.source_kind === 'direct_source_audio'}
                            <span class="badge badge-accent" style="font-size: 10px; padding: 1px 5px;">Direct</span>
                          {:else if item.source_kind === 'ytm_atv' || item.source_kind === 'spotify_matched_atv'}
                            <span class="badge badge-ok" style="font-size: 10px; padding: 1px 5px;">ATV</span>
                          {:else if item.source_kind === 'ytm_catalogue_song' || item.source_kind === 'spotify_matched_catalogue_song'}
                            <span class="badge badge-info" style="font-size: 10px; padding: 1px 5px;">Song</span>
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
                  {#if viewTab === 'completed'}
                    <td class="muted" style="white-space: nowrap;">
                      {formatTimeShort(item.completed_at || item.updated_at)}
                    </td>
                    <td class="muted" style="white-space: nowrap;">
                      {item.total_bytes ? formatBytes(item.total_bytes) : (item.output_format?.toUpperCase() || '—')}
                    </td>
                  {:else}
                    <td style="width: 138px;">
                      <div class="progress">
                        <div
                          class="progress-fill {isRunning ? 'active-sheen' : item.status === 'completed' || item.status === 'skipped' ? 'ok' : item.status === 'failed' ? 'err' : item.status === 'paused' ? 'warn' : ''}"
                          style="width: {(item.status === 'converting' || item.status === 'resolving' || item.status === 'verifying') && item.progress_percent === 0 ? 100 : item.progress_percent}%"
                        ></div>
                      </div>
                      <div class="muted" style="font-size: 11px; margin-top: 2px;">
                        {#if (item.status === 'converting' || item.status === 'resolving' || item.status === 'verifying') && item.progress_percent === 0}
                          {item.stage}
                        {:else}
                          {Math.round(item.progress_percent)}% · {item.stage}
                        {/if}
                      </div>
                    </td>
                    <td class="muted" style="white-space: nowrap;">
                      {#if item.speed_text}
                        {item.speed_text}{#if item.eta_text} · {item.eta_text}{/if}
                      {:else if item.status === 'downloading'}
                        Calculating…
                      {:else if item.status === 'resolving' || item.status === 'converting' || item.status === 'verifying'}
                        Preparing…
                      {:else if item.total_bytes}
                        {formatBytes(item.total_bytes)}
                      {:else}
                        —
                      {/if}
                    </td>
                  {/if}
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
                        <button class="btn btn-ghost btn-sm" title="Remove record (keeps file on disk)" onclick={() => askRemoveSingle(item)}>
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
  {/if}
</div>

{#if selectedItem}
  <div class="modal-backdrop" role="dialog" aria-modal="true" aria-label="Activity Details">
    <div class="modal" style="width: min(640px, 100%);">
      <div class="modal-header">
        <h2>{selectedItem.title}</h2>
        <button type="button" class="btn btn-ghost btn-sm" aria-label="Close details" onclick={() => (selectedItem = null)}><Icon name="x" /></button>
      </div>
      <div class="modal-body">
        {#if selectedItem.thumbnail_url && !brokenThumbs.has(selectedItem.id)}
          <div class="row" style="gap: 12px; align-items: center;">
            <img
              class="detail-thumb"
              src={selectedItem.thumbnail_url}
              alt={selectedItem.title}
              onerror={() => selectedItem && markThumbBroken(selectedItem.id)}
            />
            <div style="min-width: 0;">
              <div style="font-weight: 600;">{selectedItem.title}</div>
              <div class="muted" style="font-size: 12px;">
                {selectedItem.subtitle || sourceLabel(selectedItem.source)}
                {#if selectedItem.source_kind === 'direct_source_audio'}
                  · Direct Download
                {/if}
              </div>
            </div>
          </div>
        {/if}
        <div class="grid-2">
          <div><span class="field-label">Status</span><div>{statusLabel(selectedItem.status)} ({selectedItem.stage})</div></div>
          <div><span class="field-label">Subsystem / Provider</span><div>{sourceLabel(selectedItem.source)} · {selectedItem.provider_label}</div></div>
          <div><span class="field-label">Category / Operation</span><div>{categoryLabel(selectedItem.media_category)} · {operationLabel(selectedItem.operation)}</div></div>
          <div><span class="field-label">Formats</span><div>{selectedItem.input_format?.toUpperCase() || '—'} → {selectedItem.output_format?.toUpperCase() || '—'}</div></div>
          <div><span class="field-label">Size</span><div>{selectedItem.total_bytes ? formatBytes(selectedItem.total_bytes) : selectedItem.downloaded_bytes ? formatBytes(selectedItem.downloaded_bytes) : '—'}</div></div>
          <div><span class="field-label">Updated</span><div>{formatTimeShort(selectedItem.completed_at || selectedItem.updated_at)}</div></div>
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
