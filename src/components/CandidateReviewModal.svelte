<script lang="ts">
  import Icon from './Icon.svelte';
  import { dialogFocusTrap } from '../lib/a11y';
  import { formatDuration } from '../lib/format';
  import type { MatchCandidate, TrackJob } from '../lib/types';

  interface Props {
    job: TrackJob;
    autoThreshold: number;
    allowAutoApprove: boolean;
    onClose: () => void;
    onApprove: (candidate: MatchCandidate, authorized: boolean, remember: boolean) => Promise<void>;
    onApproveExactSource?: (jobId: string) => Promise<void>;
  }

  let { job, autoThreshold, allowAutoApprove, onClose, onApprove, onApproveExactSource }: Props = $props();

  let selectedIdx = $state(0);
  let customUrl = $state('');
  let authorized = $state(false);
  let remember = $state(true);
  let saving = $state(false);
  let errorMsg = $state('');

  let isDirectYouTubeAeri = $derived(
    job.resolution_strategy === 'direct_youtube_aeri' ||
      (!job.resolution_strategy &&
        (job.origin_provider === 'youtube' ||
          job.origin_provider === 'youtube_music' ||
          job.provider === 'youtube' ||
          job.provider === 'youtube_music')),
  );

  let exactOriginalUrl = $derived(
    job.track.source_url?.trim() ||
      (job.track.source_ids?.youtube
        ? `https://www.youtube.com/watch?v=${job.track.source_ids.youtube}`
        : ''),
  );

  let canUseExactOriginalUrl = $derived(
    Boolean(
      onApproveExactSource &&
        exactOriginalUrl &&
        /^https?:\/\//i.test(exactOriginalUrl) &&
        !exactOriginalUrl.toLowerCase().includes('spotify.com'),
    ),
  );

  let visibleCandidates = $derived(
    isDirectYouTubeAeri
      ? job.candidates.filter(
          (c) =>
            !c.is_fallback_source &&
            c.source_provenance !== 'youtube_original_upload' &&
            c.authorization_basis !== 'fallback_youtube_video',
        )
      : job.candidates,
  );

  let lastJobId = '';
  $effect(() => {
    if (job.job_id !== lastJobId) {
      lastJobId = job.job_id;
      authorized = false;
      errorMsg = '';
      if (job.selected_candidate) {
        const found = visibleCandidates.findIndex((c) => c.url === job.selected_candidate?.url);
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

  let selectedCandidate = $derived<MatchCandidate | null>(visibleCandidates[selectedIdx] ?? null);
  let needsAuthCheckbox = $derived.by(() => {
    const c = selectedCandidate;
    if (!c) return false;
    if (c.is_authorized_source) return false;
    if (c.catalogue_validation_passed === false) return true;
    if (allowAutoApprove && c.confidence >= autoThreshold) return false;
    return true;
  });

  function sourceClassLabel(c: MatchCandidate): string {
    if (c.media_class === 'official_art_track' || c.music_video_type === 'MUSIC_VIDEO_TYPE_ATV') {
      return 'Official Art Track';
    }
    if (c.media_class === 'ytm_catalogue_song') {
      return 'YTM Catalogue Song';
    }
    if (c.media_class === 'official_music_video') {
      return 'Official Music Video (Fallback)';
    }
    if (c.media_class === 'user_generated_video') {
      return 'User Upload (Fallback)';
    }
    if (c.is_fallback_source) {
      return 'Fallback Video';
    }
    return 'Discovery Result';
  }

  function validationReasons(c: MatchCandidate): string[] {
    if (c.catalogue_validation_reasons && c.catalogue_validation_reasons.length > 0) {
      return c.catalogue_validation_reasons;
    }
    return c.rejection_reasons;
  }

  function scoreBadgeClass(c: MatchCandidate): string {
    if (c.catalogue_validation_passed === false) {
      return 'badge-warn';
    }
    if (c.confidence >= autoThreshold) return 'badge-ok';
    if (c.confidence >= 0.55) return 'badge-warn';
    return 'badge-err';
  }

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

  async function handleExactOriginalUrl() {
    if (!onApproveExactSource || !canUseExactOriginalUrl) return;
    saving = true;
    errorMsg = '';
    try {
      await onApproveExactSource(job.job_id);
      onClose();
    } catch (e) {
      errorMsg = String(e);
    } finally {
      saving = false;
    }
  }
</script>

<div class="modal-backdrop" role="dialog" aria-modal="true" aria-label="Review Audio Source" use:dialogFocusTrap={{ onClose }}>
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

      {#if isDirectYouTubeAeri}
        <div class="notice notice-info">
          Direct YouTube Audio mode uses native YouTube Music catalogue songs only. Ordinary YouTube video uploads are never offered or downloaded as automatic Audio fallbacks.
        </div>
      {/if}

      {#if visibleCandidates.length > 0}
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <th></th>
                <th title="Metadata similarity score (0–100%). Automatic catalogue approval requires passing strict song-identity validation separately.">Score</th>
                <th>Title</th>
                <th>Channel</th>
                <th>Duration</th>
                <th>Basis</th>
                <th>Notes</th>
              </tr>
            </thead>
            <tbody>
              {#each visibleCandidates as c, idx}
                {@const valReasons = validationReasons(c)}
                {@const pct = Math.round(c.confidence * 100)}
                {@const diag = c.validation_diagnostics}
                <tr onclick={() => selectCandidate(idx)} onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); selectCandidate(idx); } }} style="cursor: pointer;">
                  <td><input type="radio" name="cand" aria-label="Select {c.title}" checked={selectedIdx === idx} onchange={() => selectCandidate(idx)} /></td>
                  <td>
                    <span
                      class="badge {scoreBadgeClass(c)}"
                      title={c.catalogue_validation_passed === false
                        ? `Match score: ${pct}% — strict catalogue validation rejected this candidate`
                        : c.catalogue_validation_passed === true
                          ? `Match score: ${pct}% — strict catalogue validation passed`
                          : `Metadata match score: ${pct}%`}
                    >
                      {pct}%
                    </span>
                  </td>
                  <td class="cell-truncate" title={c.title}>
                    <div>{c.title}</div>
                    <div class="row-wrap" style="gap: 4px; margin-top: 2px;">
                      {#if c.media_class === 'official_art_track' || c.music_video_type === 'MUSIC_VIDEO_TYPE_ATV'}
                        <span class="badge badge-ok">Official Art Track</span>
                      {:else if c.media_class === 'ytm_catalogue_song'}
                        <span class="badge badge-info">YTM Catalogue Song</span>
                      {:else if c.media_class === 'official_music_video'}
                        <span class="badge badge-warn">Music Video (Fallback)</span>
                      {:else if c.media_class === 'user_generated_video'}
                        <span class="badge badge-warn">User Upload (Fallback)</span>
                      {:else if c.is_fallback_source}
                        <span class="badge badge-warn">Fallback Video</span>
                      {/if}
                      {#if c.catalogue_validation_passed === true}
                        <span class="badge badge-ok">Validation: Passed</span>
                      {:else if c.catalogue_validation_passed === false}
                        <span class="badge badge-err">Validation: Rejected</span>
                      {/if}
                    </div>
                  </td>
                  <td class="cell-truncate">{c.uploader || c.channel || '—'}</td>
                  <td>{formatDuration(c.duration_seconds)}</td>
                  <td class="muted">
                    <div>{c.authorization_basis}</div>
                    {#if c.source_provenance}
                      <div style="font-size: 10.5px;">{c.source_provenance}</div>
                    {/if}
                  </td>
                  <td style="min-width: 240px; max-width: 360px; white-space: normal; font-size: 11.5px; line-height: 1.4;">
                    <div><strong>Match score:</strong> {pct}%</div>
                    <div><strong>Source:</strong> {sourceClassLabel(c)}{c.source_provenance ? ` (${c.source_provenance})` : ''}</div>
                    {#if c.catalogue_validation_passed === true}
                      <div><strong>Validation:</strong> Passed{#if diag?.final_decision} — {diag.final_decision}{/if}</div>
                    {:else if c.catalogue_validation_passed === false}
                      <div><strong>Validation:</strong> Rejected</div>
                      <div class="muted">
                        <strong>Reason:</strong> {valReasons.length > 0 ? valReasons.join('; ') : (diag?.rejection_reason || c.matching_basis || 'Did not meet strict catalogue validation requirements.')}
                      </div>
                    {:else}
                      <div class="muted">
                        {[...c.rejection_reasons, ...c.warnings].join('; ') || c.matching_basis || 'Clean match'}
                      </div>
                    {/if}
                    {#if diag}
                      <div class="muted" style="margin-top: 4px; font-size: 11px; border-top: 1px solid var(--border-subtle, rgba(128,128,128,0.2)); padding-top: 4px;">
                        <div><strong>Known source artists:</strong> {(diag.known_source_artists && diag.known_source_artists.length > 0) ? diag.known_source_artists.join(', ') : (diag.parsed_artist || '—')}</div>
                        <div><strong>Candidate artists:</strong> {diag.candidate_artist || '—'}</div>
                        {#if diag.inferred_title_prefix}
                          <div title={diag.inferred_prefix_evidence || ''}>
                            <strong>Candidate-confirmed prefix:</strong> {diag.inferred_title_prefix}
                          </div>
                        {/if}
                        <div><strong>Base title:</strong> {diag.normalized_target_base_title || '—'} vs {diag.normalized_candidate_base_title || '—'}</div>
                        <div>
                          Title: {diag.title_validation_passed === false ? 'FAILED' : (diag.title_validation_passed === true ? 'PASSED' : '—')} ·
                          Artist: {diag.artist_validation_passed ? 'PASSED' : 'FAILED'} ·
                          Variant: {diag.variant_validation_passed ? 'PASSED' : 'FAILED'} ·
                          Qualifier: {diag.qualifier_validation_passed ? 'PASSED' : 'FAILED'} ·
                          Duration: {diag.duration_validation_passed ? 'PASSED' : 'FAILED'}
                        </div>
                      </div>
                    {/if}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <div class="empty-state">
          <h3>No official catalogue candidates available</h3>
          <p>
            {#if isDirectYouTubeAeri}
              No YouTube Music song match passed Aeri verification, and original YouTube video uploads are not used as Audio fallbacks. You may supply a verified Music URL below.
            {:else}
              Supply an authorized direct audio URL below to download this track.
            {/if}
          </p>
        </div>
      {/if}

      {#if canUseExactOriginalUrl}
        <div class="panel" style="border-color: var(--accent-border); background: var(--accent-soft); display: flex; flex-direction: column; gap: 8px;">
          <div class="row" style="justify-content: space-between; align-items: flex-start; gap: 10px; flex-wrap: wrap;">
            <div style="flex: 1; min-width: 240px;">
              <div style="font-weight: 600; font-size: 13px;">Download exact original URL (no matching)</div>
              <div class="muted" style="font-size: 11.5px; margin-top: 2px;">
                Download from the original YouTube URL exactly as supplied. Do not search YouTube Music, use Aeri, substitute a catalogue track, or rewrite to another video. Uses <code>--no-playlist</code> and preserves the full original duration.
              </div>
              <div class="mono muted" style="font-size: 11px; margin-top: 4px; word-break: break-all;">{exactOriginalUrl}</div>
            </div>
            <button
              type="button"
              class="btn btn-primary"
              disabled={saving}
              onclick={handleExactOriginalUrl}
            >
              Download exact original URL
            </button>
          </div>
          <div class="muted" style="font-size: 11px;">
            Unlike choosing a candidate or pasting a custom matched link below, exact-source mode bypasses matching, approved-source overrides, and duplicate reuse permanently for this job (survives retries and restarts).
          </div>
        </div>
      {/if}

      <div class="field">
        <span class="field-label">Or supply a custom authorized URL (manual match)</span>
        <div class="row">
          <input
            class="input"
            aria-label="Custom authorized audio URL"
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
            Match score {Math.round(selectedCandidate.confidence * 100)}% (strict validation: {selectedCandidate.catalogue_validation_passed === true ? 'Passed' : selectedCandidate.catalogue_validation_passed === false ? 'Rejected' : 'Not evaluated'}).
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
