<script lang="ts">
  import Icon from './Icon.svelte';
  import type { DependencyReport, DependencyStatus } from '../lib/types';

  interface Props {
    depReport: DependencyReport | null;
    installing: boolean;
    progressByTool: Record<string, { phase: string; message: string }>;
    overallIndex: number;
    overallTotal: number;
    onInstallAll: (depIds: string[]) => Promise<void>;
    onCancel: () => Promise<void>;
    onSkip: () => void;
    onRetryTool: (depId: string) => Promise<void>;
  }

  let {
    depReport,
    installing,
    progressByTool,
    overallIndex,
    overallTotal,
    onInstallAll,
    onCancel,
    onSkip,
    onRetryTool,
  }: Props = $props();

  const TOOL_PURPOSE: Record<string, { required: boolean; reason: string }> = {
    'yt-dlp': {
      required: true,
      reason: 'Extracts audio and video metadata and streams from supported online sources.',
    },
    ffmpeg: {
      required: true,
      reason: 'Merges video/audio streams, converts formats, and records HLS (.m3u8) playlists.',
    },
    ffprobe: {
      required: true,
      reason: 'Verifies downloaded codecs, duration, bitrates, and output file integrity.',
    },
    deno: {
      required: false,
      reason: 'Recommended JavaScript runtime that helps yt-dlp resolve modern online video formats reliably.',
    },
  };

  let deps = $derived(depReport?.dependencies ?? []);
  let needsAction = $derived(
    deps.filter((d) => !d.working || d.outdated || d.update_available).map((d) => d.id),
  );
  let overallPct = $derived(
    overallTotal > 0 ? Math.min(100, Math.round((overallIndex / overallTotal) * 100)) : 0,
  );

  function toolStatusLabel(d: DependencyStatus): string {
    const p = progressByTool[d.id];
    if (p) {
      switch (p.phase) {
        case 'checking': return 'Checking';
        case 'downloading': return 'Downloading';
        case 'verifying': return 'Verifying';
        case 'ready': return 'Ready';
        case 'failed': return 'Failed';
        case 'cancelled': return 'Cancelled';
      }
    }
    if (!d.installed) return 'Not installed';
    if (!d.working) return 'Failed';
    if (d.outdated) return 'Outdated';
    if (d.update_available) return 'Update available';
    return 'Ready';
  }

  function toolBadgeClass(d: DependencyStatus): string {
    const label = toolStatusLabel(d);
    if (label === 'Ready') return 'badge-ok';
    if (label === 'Failed' || label === 'Not installed') return 'badge-err';
    if (label === 'Downloading' || label === 'Verifying' || label === 'Checking') return 'badge-info';
    return 'badge-warn';
  }
</script>

<section class="panel dep-setup-card" aria-label="Download tools setup">
  <div class="section-head" style="margin-bottom: 8px;">
    <div>
      <h2 class="section-title" style="display: flex; align-items: center; gap: 8px;">
        <Icon name="download" size={16} />
        Set up your download tools
      </h2>
      <p class="muted" style="margin: 3px 0 0;">
        Install or update required and recommended engines once so downloads and conversions work reliably without visiting Settings.
      </p>
    </div>
    <div class="row">
      {#if installing}
        <button type="button" class="btn btn-danger btn-sm" onclick={onCancel}>
          Cancel
        </button>
      {:else}
        <button type="button" class="btn btn-ghost btn-sm" onclick={onSkip}>
          Skip for now
        </button>
        {#if needsAction.length > 0}
          <button
            type="button"
            class="btn btn-primary btn-sm"
            onclick={() => onInstallAll(needsAction)}
          >
            Install / Update recommended tools ({needsAction.length})
          </button>
        {/if}
      {/if}
    </div>
  </div>

  {#if installing && overallTotal > 0}
    <div style="display: flex; flex-direction: column; gap: 4px; margin-bottom: 10px;">
      <div class="row" style="justify-content: space-between; font-size: 12px;">
        <span>Setting up tools ({overallIndex}/{overallTotal})…</span>
        <span class="mono muted">{overallPct}%</span>
      </div>
      <div class="progress" role="progressbar" aria-valuenow={overallPct} aria-valuemin={0} aria-valuemax={100}>
        <div class="progress-fill active-sheen" style="width: {overallPct}%"></div>
      </div>
    </div>
  {/if}

  <div class="dep-setup-grid">
    {#each deps as d (d.id)}
      {@const meta = TOOL_PURPOSE[d.id] ?? { required: false, reason: 'External helper tool.' }}
      {@const prog = progressByTool[d.id]}
      <div class="dep-setup-row">
        <div style="min-width: 0; flex: 1;">
          <div class="row-wrap" style="gap: 6px;">
            <strong>{d.name}</strong>
            <span class="badge {meta.required ? 'badge-accent' : ''}">{meta.required ? 'Required' : 'Recommended'}</span>
            <span class="badge {toolBadgeClass(d)}">{toolStatusLabel(d)}</span>
            {#if d.version}
              <span class="muted mono" style="font-size: 11px;">v{d.version}{#if d.latest_version && d.update_available} → v{d.latest_version}{/if}</span>
            {/if}
          </div>
          <div class="muted" style="font-size: 11.5px; margin-top: 2px;">{meta.reason}</div>
          {#if prog?.message && (prog.phase === 'failed' || prog.phase === 'downloading' || prog.phase === 'verifying')}
            <div class="muted" style="font-size: 11.5px; margin-top: 2px; color: {prog.phase === 'failed' ? 'var(--err)' : 'var(--info)'};">
              {prog.message}
            </div>
          {/if}
        </div>
        {#if !installing && (!d.working || d.outdated || d.update_available || prog?.phase === 'failed')}
          <button type="button" class="btn btn-sm" onclick={() => onRetryTool(d.id)}>
            {prog?.phase === 'failed' ? 'Retry' : !d.installed ? 'Install' : 'Update'}
          </button>
        {/if}
      </div>
    {/each}
  </div>
</section>
