<script lang="ts">
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import { formatTimeShort, jobOverallStatus, providerLabel, statusLabel } from '../lib/format';
  import type { SessionManifest } from '../lib/types';

  interface Props {
    sessions: SessionManifest[];
    onOpenSession: (ses: SessionManifest) => void;
    onRefresh: () => void;
  }

  let { sessions, onOpenSession, onRefresh }: Props = $props();

  let search = $state('');
  let providerFilter = $state('all');
  let statusFilter = $state('all');
  let dateFilter = $state('all');
  let selectedIds = $state<Set<string>>(new Set());
  let feedback = $state('');
  let confirmAction = $state<{
    title: string;
    message: string;
    confirmLabel: string;
    run: () => Promise<void>;
  } | null>(null);

  let filtered = $derived.by(() => {
    const q = search.trim().toLowerCase();
    const now = Date.now();
    return sessions.filter((ses) => {
      if (providerFilter !== 'all' && ses.collection.source_provider !== providerFilter) return false;
      if (statusFilter !== 'all' && ses.status !== statusFilter) return false;
      if (dateFilter !== 'all') {
        const ts = new Date(ses.updated_at).getTime();
        if (Number.isFinite(ts)) {
          const ageDays = (now - ts) / (1000 * 60 * 60 * 24);
          if (dateFilter === 'today' && ageDays > 1) return false;
          if (dateFilter === '7d' && ageDays > 7) return false;
          if (dateFilter === '30d' && ageDays > 30) return false;
        }
      }
      if (q) {
        const hay = `${ses.collection.name} ${ses.collection.channel_name ?? ''} ${ses.collection.source_provider}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  });

  let allSelected = $derived(
    filtered.length > 0 && filtered.every((s) => selectedIds.has(s.session_id)),
  );

  function toggleOne(id: string) {
    const next = new Set(selectedIds);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    selectedIds = next;
  }

  function toggleAll(checked: boolean) {
    selectedIds = checked ? new Set(filtered.map((s) => s.session_id)) : new Set();
  }

  function askDeleteOne(ses: SessionManifest) {
    confirmAction = {
      title: 'Delete History Record',
      message: `Remove "${ses.collection.name}" from history?`,
      confirmLabel: 'Delete Record',
      run: async () => {
        await api.deleteSessions([ses.session_id]);
        selectedIds.delete(ses.session_id);
        feedback = `Removed "${ses.collection.name}" from history.`;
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
        const n = await api.deleteSessions(ids);
        selectedIds = new Set();
        feedback = `Deleted ${n} history record(s). Active sessions were preserved.`;
        onRefresh();
      },
    };
  }

  function askClearAll() {
    if (sessions.length === 0) return;
    confirmAction = {
      title: 'Clear Download History',
      message: `Clear all ${sessions.length} inactive history record(s)?`,
      confirmLabel: `Clear ${sessions.length} records`,
      run: async () => {
        const n = await api.clearHistory();
        selectedIds = new Set();
        feedback = `Cleared ${n} history record(s). Downloaded files on disk were kept untouched.`;
        onRefresh();
      },
    };
  }

  function counts(s: SessionManifest) {
    let completed = 0;
    let skipped = 0;
    let failed = 0;
    let review = 0;
    for (const j of s.jobs) {
      const st = jobOverallStatus(j);
      if (st === 'completed') completed++;
      else if (st === 'skipped') skipped++;
      else if (st === 'failed') failed++;
      else if (st === 'needs_review' || st === 'needs_authorization') review++;
    }
    return { completed, skipped, failed, review };
  }
</script>

<div class="page-header">
  <div>
    <h1 class="page-title">History</h1>
    <p class="page-subtitle">{sessions.length} saved session(s) · Deleting history never removes downloaded files</p>
  </div>
  <div class="row">
    {#if sessions.length > 0}
      <button class="btn btn-danger" onclick={askClearAll}>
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

  <div class="row-wrap">
    <input class="input" style="width: 240px;" bind:value={search} placeholder="Search collections…" />
    <select class="select" style="width: 150px;" bind:value={providerFilter}>
      <option value="all">All providers</option>
      <option value="spotify">Spotify</option>
      <option value="youtube_music">YouTube Music</option>
      <option value="youtube">YouTube</option>
      <option value="local_m3u">Local Import</option>
    </select>
    <select class="select" style="width: 170px;" bind:value={statusFilter}>
      <option value="all">All statuses</option>
      <option value="completed">Completed</option>
      <option value="completed_with_errors">Completed with errors</option>
      <option value="awaiting_review">Awaiting review</option>
      <option value="cancelled">Cancelled</option>
      <option value="running">Running</option>
    </select>
    <select class="select" style="width: 140px;" bind:value={dateFilter}>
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
      <p>Completed and active sessions are stored locally in SQLite with full manifests.</p>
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
            <th>Collection</th>
            <th>Provider</th>
            <th>Mode</th>
            <th>Status</th>
            <th>Summary</th>
            <th>Updated</th>
            <th>Actions</th>
          </tr>
        </thead>
        <tbody>
          {#each filtered as ses (ses.session_id)}
            {@const c = counts(ses)}
            <tr class:selected={selectedIds.has(ses.session_id)}>
              <td>
                <input
                  class="row-check"
                  type="checkbox"
                  checked={selectedIds.has(ses.session_id)}
                  onchange={() => toggleOne(ses.session_id)}
                />
              </td>
              <td class="cell-truncate" title={ses.collection.name}>
                <div style="font-weight: 500;">{ses.collection.name}</div>
                <div class="muted">{ses.jobs.length} item(s) · {ses.audio_format.toUpperCase()}</div>
              </td>
              <td><span class="badge">{providerLabel(ses.collection.source_provider)}</span></td>
              <td><span class="badge">{(ses.media_mode || 'audio').toUpperCase()}</span></td>
              <td>
                <span class="badge {ses.status === 'completed' ? 'badge-ok' : ses.status.includes('error') ? 'badge-err' : 'badge-warn'}">
                  {statusLabel(ses.status)}
                </span>
              </td>
              <td class="muted" style="white-space: nowrap;">
                {c.completed} done · {c.skipped} skip · {c.failed} fail{#if c.review > 0} · {c.review} review{/if}
              </td>
              <td class="muted" style="white-space: nowrap;">{formatTimeShort(ses.updated_at)}</td>
              <td>
                <div class="row" style="gap: 4px;">
                  <button class="btn btn-sm" onclick={() => onOpenSession(ses)}>View Jobs</button>
                  {#if ses.output_dir}
                    <button class="btn btn-ghost btn-sm" title="Open Output Folder" onclick={() => api.openFolder(ses.output_dir)}>
                      <Icon name="folder" size={13} />
                    </button>
                  {/if}
                  <button class="btn btn-ghost btn-sm" title="Delete record (keeps files on disk)" onclick={() => askDeleteOne(ses)}>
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
</div>

{#if confirmAction}
  <ConfirmDialog
    title={confirmAction.title}
    message={confirmAction.message}
    detail="Deleting history removes database records only. Downloaded audio and video files on disk are NEVER deleted."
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
