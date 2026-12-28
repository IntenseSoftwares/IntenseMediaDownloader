<script lang="ts">
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import { formatTimeShort, jobOverallStatus, providerLabel, statusLabel } from '../lib/format';
  import type { TrackJob } from '../lib/types';

  interface Props {
    jobs: TrackJob[];
    onReviewJob: (job: TrackJob) => void;
    onRefresh: () => void;
  }
  let { jobs, onReviewJob, onRefresh }: Props = $props();

  let selectedIds = $state<Set<string>>(new Set());
  let expandedId = $state<string | null>(null);
  let busy = $state(false);
  let feedback = $state('');
  let confirmAction = $state<{
    title: string;
    message: string;
    confirmLabel: string;
    run: () => Promise<void>;
  } | null>(null);

  let allSelected = $derived(jobs.length > 0 && jobs.every((j) => selectedIds.has(j.job_id)));

  function toggleOne(id: string) {
    const next = new Set(selectedIds);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    selectedIds = next;
  }

  function toggleAll(checked: boolean) {
    selectedIds = checked ? new Set(jobs.map((j) => j.job_id)) : new Set();
  }

  async function retryOne(job: TrackJob) {
    busy = true;
    try {
      await api.retryJob(job.job_id);
      feedback = `Queued retry for "${job.track.title}".`;
      onRefresh();
    } catch (e) {
      feedback = String(e);
    } finally {
      busy = false;
    }
  }

  async function retrySelected() {
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    busy = true;
    try {
      const n = await api.retryJobsBulk(ids);
      selectedIds = new Set();
      feedback = `Retrying ${n} selected item(s).`;
      onRefresh();
    } finally {
      busy = false;
    }
  }

  async function retryAll() {
    busy = true;
    try {
      const n = await api.retryAllFailed();
      selectedIds = new Set();
      feedback = `Retrying ${n} failed/paused/cancelled item(s).`;
      onRefresh();
    } finally {
      busy = false;
    }
  }

  function askRemoveSelected() {
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    confirmAction = {
      title: 'Remove Failed Entries',
      message: `Remove ${ids.length} selected failure record(s)?`,
      confirmLabel: `Remove ${ids.length}`,
      run: async () => {
        const n = await api.removeJobs(ids);
        selectedIds = new Set();
        feedback = `Removed ${n} record(s).`;
        onRefresh();
      },
    };
  }

  function askClearAllFailures() {
    if (jobs.length === 0) return;
    confirmAction = {
      title: 'Clear All Failures',
      message: `Clear ${jobs.length} failed/review entries?`,
      confirmLabel: `Clear ${jobs.length} entries`,
      run: async () => {
        const n = await api.clearJobsByStatus(['failed', 'cancelled', 'needs_review', 'needs_authorization', 'paused']);
        selectedIds = new Set();
        feedback = `Cleared ${n} failure record(s).`;
        onRefresh();
      },
    };
  }
</script>

<div class="page-header">
  <div>
    <h1 class="page-title">Failed &amp; Pending Review</h1>
    <p class="page-subtitle">{jobs.length} item(s) requiring attention, retry, or explicit fallback approval</p>
  </div>
  <div class="row">
    {#if jobs.length > 0}
      <button class="btn btn-primary" disabled={busy} onclick={retryAll}>
        <Icon name="refresh" size={14} /> Retry All
      </button>
      <button class="btn btn-danger" disabled={busy} onclick={askClearAllFailures}>
        <Icon name="trash" size={14} /> Clear All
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

  {#if selectedIds.size > 0}
    <div class="bulk-bar">
      <span style="font-weight: 500;">{selectedIds.size} selected</span>
      <div class="row">
        <button class="btn btn-sm" onclick={() => (selectedIds = new Set())}>Clear Selection</button>
        <button class="btn btn-primary btn-sm" disabled={busy} onclick={retrySelected}>
          Retry Selected ({selectedIds.size})
        </button>
        <button class="btn btn-danger btn-sm" disabled={busy} onclick={askRemoveSelected}>
          Remove Selected ({selectedIds.size})
        </button>
      </div>
    </div>
  {/if}

  {#if jobs.length === 0}
    <div class="empty-state">
      <h3>Everything is clear</h3>
      <p>No failed downloads, paused tasks, or tracks awaiting Music catalogue fallback review right now.</p>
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
                aria-label="Select all failed entries"
              />
            </th>
            <th>Track / Video</th>
            <th>Provider</th>
            <th>Status</th>
            <th>Reason</th>
            <th>Updated</th>
            <th>Actions</th>
          </tr>
        </thead>
        <tbody>
          {#each jobs as job (job.job_id)}
            {@const st = jobOverallStatus(job)}
            <tr class:selected={selectedIds.has(job.job_id)}>
              <td>
                <input
                  class="row-check"
                  type="checkbox"
                  checked={selectedIds.has(job.job_id)}
                  onchange={() => toggleOne(job.job_id)}
                />
              </td>
              <td class="cell-truncate">
                <div style="font-weight: 500;">{job.track.title || 'Untitled'}</div>
                <div class="muted">{job.track.artists.join(', ') || job.track.primary_artist || '—'}</div>
              </td>
              <td><span class="badge">{providerLabel(job.provider)}</span></td>
              <td>
                <span class="badge {st === 'failed' ? 'badge-err' : 'badge-warn'}">{statusLabel(st)}</span>
              </td>
              <td class="cell-truncate muted" title={job.error_message || ''}>{job.error_message || '—'}</td>
              <td class="muted" style="white-space: nowrap;">{formatTimeShort(job.updated_at)}</td>
              <td>
                <div class="row" style="gap: 4px;">
                  <button class="btn btn-ghost btn-sm" title="Diagnostics" onclick={() => (expandedId = expandedId === job.job_id ? null : job.job_id)}>
                    <Icon name="info" size={13} />
                  </button>
                  {#if st === 'needs_review' || st === 'needs_authorization'}
                    <button class="btn btn-primary btn-sm" onclick={() => onReviewJob(job)}>Review</button>
                  {:else}
                    <button class="btn btn-sm" onclick={() => onReviewJob(job)}>Review</button>
                    <button class="btn btn-primary btn-sm" disabled={busy} onclick={() => retryOne(job)}>
                      {st === 'paused' ? 'Resume' : 'Retry'}
                    </button>
                  {/if}
                  <button
                    class="btn btn-ghost btn-sm"
                    title="Remove record"
                    onclick={async () => {
                      await api.removeJobs([job.job_id]);
                      selectedIds.delete(job.job_id);
                      onRefresh();
                    }}
                  >
                    <Icon name="trash" size={13} />
                  </button>
                </div>
              </td>
            </tr>
            {#if expandedId === job.job_id}
              <tr>
                <td colspan="7" style="background: var(--bg-subtle); padding: 12px 16px;">
                  <div class="field-label">Diagnostics</div>
                  <div class="diag-grid">
                    <div class="diag-item"><strong>Metadata:</strong> {job.stages.metadata}</div>
                    <div class="diag-item"><strong>Matching:</strong> {job.stages.matching}</div>
                    <div class="diag-item"><strong>Download:</strong> {job.stages.downloading}</div>
                    <div class="diag-item"><strong>Convert:</strong> {job.stages.conversion}</div>
                    <div class="diag-item"><strong>Tagging:</strong> {job.stages.tagging}</div>
                    <div class="diag-item"><strong>Artwork:</strong> {job.stages.artwork}</div>
                    <div class="diag-item"><strong>Verify:</strong> {job.stages.verification}</div>
                    <div class="diag-item"><strong>Retries:</strong> {job.retries_used}</div>
                  </div>
                  {#if job.error_message}
                    <div class="mono muted" style="margin-top: 8px; word-break: break-word;">Error: {job.error_message}</div>
                  {/if}
                  {#if job.selection_note}
                    <div class="muted" style="margin-top: 4px;">Selection note: {job.selection_note}</div>
                  {/if}
                  <div class="mono muted" style="margin-top: 4px; word-break: break-all;">
                    URL: {job.selected_candidate?.url || job.track.source_url || '—'}
                  </div>
                </td>
              </tr>
            {/if}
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
    detail="Only database failure records are removed. Downloaded files on disk are NOT deleted."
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
