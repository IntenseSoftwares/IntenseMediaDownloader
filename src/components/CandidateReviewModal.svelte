<script lang="ts">
  import Icon from './Icon.svelte';
  import { formatDuration } from '../lib/format';
  import type { MatchCandidate, TrackJob } from '../lib/types';

  interface Props {
    job: TrackJob;
    autoThreshold: number;
    allowAutoApprove: boolean;
    onClose: () => void;
    onApprove: (candidate: MatchCandidate, authorized: boolean, remember: boolean) => Promise<void>;
  }

  let { job, autoThreshold, allowAutoApprove, onClose, onApprove }: Props = $props();

  let selectedIdx = $state(0);
  let customUrl = $state('');
  let authorized = $state(false);
  let remember = $state(true);
  let saving = $state(false);
  let errorMsg = $state('');

  let lastJobId = '';
  $effect(() => {
    if (job.job_id !== lastJobId) {
      lastJobId = job.job_id;
      authorized = false;
      errorMsg = '';
      if (job.selected_candidate) {
        const found = job.candidates.findIndex((c) => c.url === job.selected_candidate?.url);
        selectedIdx = found >= 0 ? found : 0;
      } else {
        selectedIdx = 0;
      }
    }
  });

  function selectCandidate(idx: number) {
    if (selectedIdx !== idx) {
      selectedIdx = idx;
      authorized = false;
      errorMsg = '';
    }
  }

  let selectedCandidate = $derived<MatchCandidate | null>(job.candidates[selectedIdx] ?? null);
  let needsAuthCheckbox = $derived.by(() => {
    const c = selectedCandidate;
    if (!c) return false;
    if (c.is_authorized_source) return false;
    if (allowAutoApprove && c.confidence >= autoThreshold) return false;
    return true;
  });

  async function handleApproveSelected() {
    if (!selectedCandidate) {
      errorMsg = 'No candidates available. Enter a custom authorized URL below.';
      return;
    }
    if (needsAuthCheckbox && !authorized) {
      errorMsg = 'Confirm that you have permission to download this discovery source first.';
      return;
    }
    saving = true;
    errorMsg = '';
    try {
      await onApprove(selectedCandidate, true, remember);
      onClose();
    } catch (e) {
      errorMsg = String(e);
    } finally {
      saving = false;
    }
  }

  async function handleUseCustomUrl() {
    const url = customUrl.trim();
    if (!/^https?:\/\//i.test(url)) {
      errorMsg = 'Enter a valid http:// or https:// audio source URL.';
      return;
    }
    const cand: MatchCandidate = {
      candidate_id: `custom_${Date.now()}`,
      url,
      title: job.track.title || url,
      uploader: 'User-supplied URL',
      channel: 'User-supplied URL',
      duration_seconds: job.track.duration_seconds,
      album: job.track.album,
      artist: job.track.primary_artist,
      release_year: job.track.release_year,
      license: null,
      provider: 'user_custom',
      thumbnail_url: job.track.artwork_url,
      source_codec: null,
      source_bitrate_kbps: null,
      source_sample_rate: null,
      source_channels: null,
      source_is_lossless: false,
      is_authorized_source: true,
      authorization_basis: 'user_supplied_url',
      confidence: 1,
      score_breakdown: {},
      rejection_reasons: [],
      warnings: [],
    };
    saving = true;
    errorMsg = '';
    try {
      await onApprove(cand, true, remember);
      onClose();
    } catch (e) {
      errorMsg = String(e);
    } finally {
      saving = false;
    }
  }
</script>

<div class="modal-backdrop" role="dialog" aria-modal="true" aria-label="Review Audio Source">
  <div class="modal">
    <div class="modal-header">
      <h2>Review Audio Source</h2>
      <button class="btn btn-ghost btn-sm" onclick={onClose} aria-label="Close"><Icon name="x" /></button>
    </div>
    <div class="modal-body">
      <div class="panel">
        <div style="font-weight: 600; font-size: 14px;">
          {job.track.artists.join(', ') || job.track.primary_artist || 'Unknown Artist'} — {job.track.title}
        </div>
        <div class="muted" style="margin-top: 3px;">
          Album: {job.track.album || '—'} · Duration: {formatDuration(job.track.duration_seconds)} ·
          Year: {job.track.release_year || '—'} · ISRC: {job.track.isrc || '—'}
        </div>
        {#if job.error_message}
          <div class="muted" style="margin-top: 5px;">{job.error_message}</div>
        {/if}
      </div>

      {#if errorMsg}
        <div class="notice notice-err">{errorMsg}</div>
      {/if}

      {#if job.candidates.length > 0}
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <th></th>
                <th>Conf.</th>
                <th>Title</th>
                <th>Channel</th>
                <th>Duration</th>
                <th>Basis</th>
                <th>Notes</th>
              </tr>
            </thead>
            <tbody>
              {#each job.candidates as c, idx}
                <tr onclick={() => selectCandidate(idx)} style="cursor: pointer;">
                  <td><input type="radio" name="cand" checked={selectedIdx === idx} onchange={() => selectCandidate(idx)} /></td>
                  <td>
                    <span class="badge {c.confidence >= autoThreshold ? 'badge-ok' : c.confidence >= 0.55 ? 'badge-warn' : 'badge-err'}">
                      {Math.round(c.confidence * 100)}%
                    </span>
                  </td>
                  <td class="cell-truncate" title={c.title}>
                    <div>{c.title}</div>
                    {#if c.media_class === 'official_art_track' || c.music_video_type === 'MUSIC_VIDEO_TYPE_ATV'}
                      <span class="badge badge-ok" style="margin-top: 2px;">Official Art Track</span>
                    {:else if c.media_class === 'ytm_catalogue_song'}
                      <span class="badge badge-info" style="margin-top: 2px;">YTM Catalogue Song</span>
                    {:else if c.media_class === 'official_music_video'}
                      <span class="badge badge-warn" style="margin-top: 2px;">Music Video (Fallback)</span>
                    {:else if c.media_class === 'user_generated_video'}
                      <span class="badge badge-warn" style="margin-top: 2px;">User Upload (Fallback)</span>
                    {:else if c.is_fallback_source}
                      <span class="badge badge-warn" style="margin-top: 2px;">Fallback Video</span>
                    {/if}
                  </td>
                  <td class="cell-truncate">{c.uploader || c.channel || '—'}</td>
                  <td>{formatDuration(c.duration_seconds)}</td>
                  <td class="muted">
                    <div>{c.authorization_basis}</div>
                    {#if c.source_provenance}
                      <div style="font-size: 10.5px;">{c.source_provenance}</div>
                    {/if}
                  </td>
                  <td class="cell-truncate muted" title={[...c.rejection_reasons, ...c.warnings, c.matching_basis || ''].filter(Boolean).join('; ')}>
                    {[...c.rejection_reasons, ...c.warnings].join('; ') || c.matching_basis || 'Clean match'}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <div class="empty-state">
          <h3>No candidates discovered</h3>
          <p>Supply an authorized direct audio URL below to download this track.</p>
        </div>
      {/if}

      <div class="field">
        <span class="field-label">Or supply a custom authorized URL</span>
        <div class="row">
          <input
            class="input"
            bind:value={customUrl}
            placeholder="https://music.youtube.com/watch?v=... or direct audio URL"
          />
          <button class="btn" onclick={handleUseCustomUrl} disabled={saving}>Use URL</button>
        </div>
      </div>

      {#if needsAuthCheckbox}
        <label class="check-row">
          <input type="checkbox" bind:checked={authorized} />
          <span>I confirm I have permission / rights to download this unverified discovery source.</span>
        </label>
      {:else if selectedCandidate}
        <div class="muted">
          {#if selectedCandidate.is_authorized_source}
            Authorized source ({selectedCandidate.authorization_basis}).
          {:else}
            High-confidence match ({Math.round(selectedCandidate.confidence * 100)}% ≥ {Math.round(autoThreshold * 100)}%).
          {/if}
        </div>
      {/if}
      <label class="check-row">
        <input type="checkbox" bind:checked={remember} />
        <span>Save this approved source for future reuse</span>
      </label>
    </div>
    <div class="modal-footer" style="justify-content: space-between; gap: 12px;">
      <div class="muted" style="font-size: 11.5px;">
        Approving marks this track as <strong>Ready</strong> and wakes the download scheduler immediately without restarting the rest of the playlist.
      </div>
      <div class="row">
        <button class="btn" onclick={onClose}>Cancel</button>
        <button class="btn btn-primary" onclick={handleApproveSelected} disabled={saving || !selectedCandidate}>
          Approve &amp; Queue
        </button>
      </div>
    </div>
  </div>
</div>
