<script lang="ts">
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import { jobOverallStatus, providerLabel, statusLabel } from '../lib/format';
  import type { TrackJob } from '../lib/types';

  interface Props {
    jobs: TrackJob[];
    onReviewJob: (job: TrackJob) => void;
    onRefresh: () => void;
  }

  let { jobs, onReviewJob, onRefresh }: Props = $props();

  let search = $state('');
  let statusFilter = $state('all');
  let modeFilter = $state('all');
  let providerFilter = $state('all');
  let selectedIds = $state<Set<string>>(new Set());
  let selectedJob = $state<TrackJob | null>(null);
  let feedback = $state('');
  let confirmAction = $state<{
    title: string;
    message: string;
    detail: string;
    confirmLabel: string;
    run: () => Promise<void>;
  } | null>(null);

  let filtered = $derived.by(() => {
    const q = search.trim().toLowerCase();
    return jobs.filter((j) => {
      const st = jobOverallStatus(j);
      if (statusFilter !== 'all' && st !== statusFilter) return false;
      if (modeFilter !== 'all' && j.media_mode !== modeFilter) return false;
      if (providerFilter !== 'all' && j.provider !== providerFilter) return false;
      if (q) {
        const hay = `${j.track.title} ${j.track.primary_artist} ${j.collection_name ?? ''} ${j.provider}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  });

  let activeCount = $derived(jobs.filter((j) => jobOverallStatus(j) === 'running').length);
  let readyCount = $derived(jobs.filter((j) => jobOverallStatus(j) === 'ready').length);
  let pendingCount = $derived(jobs.filter((j) => jobOverallStatus(j) === 'pending').length);
  let reviewCount = $derived(
    jobs.filter((j) => ['needs_review', 'needs_authorization'].includes(jobOverallStatus(j))).length,
  );
  let completedCount = $derived(jobs.filter((j) => ['completed', 'skipped'].includes(jobOverallStatus(j))).length);
  let cancelledCount = $derived(jobs.filter((j) => jobOverallStatus(j) === 'cancelled').length);

  let selectableFiltered = $derived(filtered.filter((j) => jobOverallStatus(j) !== 'running'));
  let allSelected = $derived(
    selectableFiltered.length > 0 && selectableFiltered.every((j) => selectedIds.has(j.job_id)),
  );
  let selectedRemovable = $derived(
    Array.from(selectedIds).filter((id) => {
      const j = jobs.find((x) => x.job_id === id);
      return j && jobOverallStatus(j) !== 'running';
    }),
  );

  function toggleOne(id: string) {
    const next = new Set(selectedIds);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    selectedIds = next;
  }

  function toggleAll(checked: boolean) {
    if (checked) {
      selectedIds = new Set(selectableFiltered.map((j) => j.job_id));
    } else {
      selectedIds = new Set();
    }
  }

  function askClearByStatus(label: string, statuses: string[], count: number) {
    if (count === 0) return;
    confirmAction = {
      title: `Clear ${label}`,
      message: `Clear ${count} ${label.toLowerCase()} record(s) from the queue?`,
      detail: 'Only database queue records are removed. Downloaded media files on disk are NOT deleted. Active downloads are skipped.',
      confirmLabel: `Clear ${count} entries`,
      run: async () => {
        const n = await api.clearJobsByStatus(statuses);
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
      detail: 'This removes queue records only and does NOT delete downloaded files on disk.',
      confirmLabel: `Remove ${ids.length}`,
      run: async () => {
        const n = await api.removeJobs(ids);
        selectedIds = new Set();
        feedback = `Removed ${n} queue record(s).`;
        onRefresh();
      },
    };
  }

  function askRemoveSingle(job: TrackJob) {
    confirmAction = {
      title: 'Remove Entry',
      message: `Remove "${job.track.title || 'Untitled'}" from the queue?`,
      detail: 'Removing this entry does NOT delete any file from disk.',
      confirmLabel: 'Remove',
      run: async () => {
        await api.removeJobs([job.job_id]);
        selectedIds.delete(job.job_id);
        feedback = `Removed "${job.track.title}".`;
        onRefresh();
      },
    };
  }

  function askDeleteDiskFile(job: TrackJob) {
    if (!job.output_path) return;
    confirmAction = {
      title: 'Delete Downloaded File from Disk',
      message: `Permanently delete this media file from disk?\n${job.output_path}`,
      detail: 'Warning: This deletes the actual file on your computer. It cannot be undone.',
      confirmLabel: 'Delete File',
      run: async () => {
        const deleted = await api.deleteDownloadedFile(job.job_id);
        feedback = deleted ? `Deleted file for "${job.track.title}".` : 'File was not found on disk.';
        selectedJob = null;
        onRefresh();
      },
    };
  }

  async function copyUrl(job: TrackJob) {
    const url = job.selected_candidate?.url || job.track.source_url || '';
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
    <h1 class="page-title">Downloads</h1>
    <p class="page-subtitle">
      {jobs.length} tracked item(s) · {activeCount} active{#if readyCount > 0} · {readyCount} ready{/if} · {pendingCount} pending{#if reviewCount > 0} · {reviewCount} awaiting review{/if}
    </p>
  </div>
  <div class="row-wrap">
    <button class="btn" onclick={() => api.pauseAll()} disabled={activeCount === 0 && readyCount === 0 && pendingCount === 0}>
      <Icon name="pause" size={14} /> Pause All
    </button>
    <button class="btn btn-danger" onclick={() => api.cancelAll()} disabled={activeCount === 0 && readyCount === 0 && pendingCount === 0}>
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

  <div class="row-wrap" style="justify-content: space-between;">
    <div class="row-wrap">
      <input class="input" style="width: 240px;" bind:value={search} placeholder="Search downloads…" />
      <select class="select" style="width: 160px;" bind:value={statusFilter}>
        <option value="all">All statuses</option>
        <option value="running">Running</option>
        <option value="ready">Ready</option>
        <option value="pending">Pending</option>
        <option value="paused">Paused</option>
        <option value="completed">Completed</option>
        <option value="skipped">Skipped</option>
        <option value="needs_review">Needs Review</option>
        <option value="needs_authorization">Needs Authorization</option>
        <option value="failed">Failed</option>
        <option value="cancelled">Cancelled</option>
      </select>
      <select class="select" style="width: 145px;" bind:value={providerFilter}>
        <option value="all">All providers</option>
        <option value="spotify">Spotify</option>
        <option value="youtube_music">YouTube Music</option>
        <option value="youtube">YouTube</option>
        <option value="direct">Direct / Import</option>
      </select>
      <select class="select" style="width: 120px;" bind:value={modeFilter}>
        <option value="all">All modes</option>
        <option value="audio">Audio</option>
        <option value="video">Video</option>
      </select>
    </div>

    <div class="row-wrap">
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
    </div>
  </div>

  {#if selectedRemovable.length > 0}
    <div class="bulk-bar">
      <span style="font-weight: 500;">{selectedRemovable.length} selected</span>
      <div class="row">
        <button class="btn btn-sm" onclick={() => (selectedIds = new Set())}>Clear Selection</button>
        <button class="btn btn-danger btn-sm" onclick={askRemoveSelected}>
          <Icon name="trash" size={13} /> Remove Selected ({selectedRemovable.length})
        </button>
      </div>
    </div>
  {/if}

  {#if filtered.length === 0}
    <div class="empty-state">
      <h3>No downloads match this view</h3>
      <p>Queue a track, album, playlist, channel, or video from the Dashboard.</p>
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
            <th>Provider</th>
            <th>Collection</th>
            <th>Progress</th>
            <th>Speed / ETA</th>
            <th>Status</th>
            <th>Actions</th>
          </tr>
        </thead>
        <tbody>
          {#each filtered as job (job.job_id)}
            {@const st = jobOverallStatus(job)}
            {@const isRunning = st === 'running'}
            <tr class:selected={selectedIds.has(job.job_id)}>
              <td>
                <input
                  class="row-check"
                  type="checkbox"
                  checked={selectedIds.has(job.job_id)}
                  disabled={isRunning}
                  title={isRunning ? 'Cancel active download before removing' : 'Select entry'}
                  onchange={() => toggleOne(job.job_id)}
                />
              </td>
              <td class="cell-truncate" title={job.track.title}>
                <div style="font-weight: 500;">{job.track.title || 'Untitled'}</div>
                <div class="row" style="gap: 5px; margin-top: 1px;">
                  <span class="muted" style="overflow: hidden; text-overflow: ellipsis;">
                    {job.track.artists.join(', ') || job.track.primary_artist || '—'}
                  </span>
                  {#if job.source_kind === 'ytm_atv' || job.source_kind === 'spotify_matched_atv'}
                    <span class="badge badge-ok" style="font-size: 10px; padding: 1px 5px;">ATV</span>
                  {:else if job.is_fallback_source}
                    <span class="badge badge-warn" style="font-size: 10px; padding: 1px 5px;">Fallback</span>
                  {/if}
                </div>
              </td>
              <td><span class="badge">{providerLabel(job.provider)}</span></td>
              <td class="cell-truncate muted">{job.collection_name || '—'}</td>
              <td style="width: 140px;">
                <div class="progress">
                  <div
                    class="progress-fill {isRunning ? 'active-sheen' : st === 'completed' || st === 'skipped' ? 'ok' : st === 'failed' ? 'err' : st === 'paused' ? 'warn' : ''}"
                    style="width: {job.progress_percent}%"
                  ></div>
                </div>
                <div class="muted" style="font-size: 11px; margin-top: 2px;">{Math.round(job.progress_percent)}% · {job.current_stage}</div>
              </td>
              <td class="muted" style="white-space: nowrap;">
                {job.speed_text || '—'}{#if job.eta_text} · {job.eta_text}{/if}
              </td>
              <td>
                <span class="badge {st === 'completed' || st === 'skipped' ? 'badge-ok' : st === 'failed' ? 'badge-err' : isRunning ? 'badge-info' : st === 'ready' ? 'badge-accent' : 'badge-warn'}">
                  {statusLabel(st)}
                </span>
              </td>
              <td>
                <div class="row" style="gap: 3px;">
                  {#if isRunning || st === 'ready' || st === 'pending'}
                    <button class="btn btn-ghost btn-sm" title="Pause" onclick={() => api.pauseJob(job.job_id)}><Icon name="pause" size={13} /></button>
                    <button class="btn btn-ghost btn-sm" title="Cancel" onclick={() => api.cancelJob(job.job_id)}><Icon name="x" size={13} /></button>
                  {/if}
                  {#if ['failed', 'paused', 'cancelled'].includes(st)}
                    <button class="btn btn-sm" onclick={() => api.retryJob(job.job_id)}>
                      {st === 'paused' ? 'Resume' : 'Retry'}
                    </button>
                  {/if}
                  {#if ['needs_review', 'needs_authorization'].includes(st)}
                    <button class="btn btn-primary btn-sm" onclick={() => onReviewJob(job)}>Review</button>
                  {/if}
                  {#if job.output_path || job.target_dir}
                    <button class="btn btn-ghost btn-sm" title="Open Folder" onclick={() => api.openFolder(job.output_path || job.target_dir || '')}><Icon name="folder" size={13} /></button>
                  {/if}
                  <button class="btn btn-ghost btn-sm" title="Copy URL" onclick={() => copyUrl(job)}><Icon name="copy" size={13} /></button>
                  <button class="btn btn-ghost btn-sm" title="Details" onclick={() => (selectedJob = job)}>Info</button>
                  {#if !isRunning}
                    <button class="btn btn-ghost btn-sm" title="Remove from queue (keeps file on disk)" onclick={() => askRemoveSingle(job)}>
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

{#if selectedJob}
  <div class="modal-backdrop" role="dialog" aria-modal="true" aria-label="Download Details">
    <div class="modal" style="width: min(640px, 100%);">
      <div class="modal-header">
        <h2>{selectedJob.track.title}</h2>
        <button class="btn btn-ghost btn-sm" onclick={() => (selectedJob = null)}><Icon name="x" /></button>
      </div>
      <div class="modal-body">
        <div class="grid-2">
          <div><span class="field-label">Status</span><div>{statusLabel(jobOverallStatus(selectedJob))}</div></div>
          <div><span class="field-label">Mode / Provider</span><div>{selectedJob.media_mode.toUpperCase()} · {providerLabel(selectedJob.provider)}</div></div>
          <div><span class="field-label">Artwork</span><div>{selectedJob.artwork_status}</div></div>
          <div><span class="field-label">Source Kind</span><div>{selectedJob.source_kind || '—'}{#if selectedJob.is_fallback_source} (Fallback){/if}</div></div>
          <div><span class="field-label">Folder Icon</span><div>{selectedJob.folder_icon_status || '—'}</div></div>
          <div><span class="field-label">Retries Used</span><div>{selectedJob.retries_used}</div></div>
        </div>
        {#if selectedJob.selection_note}
          <div class="notice notice-info">{selectedJob.selection_note}</div>
        {/if}
        {#if selectedJob.quality}
          <div class="notice notice-info">{selectedJob.quality.honest_note}</div>
        {/if}
        {#if selectedJob.error_message}
          <div class="notice notice-err">{selectedJob.error_message}</div>
        {/if}
        <div class="field">
          <span class="field-label">Destination</span>
          <div class="mono muted" style="word-break: break-all;">{selectedJob.output_path || selectedJob.target_dir || '—'}</div>
        </div>
        <div class="field">
          <span class="field-label">Source URL</span>
          <div class="mono muted" style="word-break: break-all;">{selectedJob.selected_candidate?.url || selectedJob.track.source_url || '—'}</div>
        </div>
      </div>
      <div class="modal-footer" style="justify-content: space-between;">
        <div>
          {#if selectedJob.output_path && jobOverallStatus(selectedJob) !== 'running'}
            <button class="btn btn-danger btn-sm" onclick={() => selectedJob && askDeleteDiskFile(selectedJob)}>
              Delete File from Disk…
            </button>
          {/if}
        </div>
        <button class="btn" onclick={() => (selectedJob = null)}>Close</button>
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
