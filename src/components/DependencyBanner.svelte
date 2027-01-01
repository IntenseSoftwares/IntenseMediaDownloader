<script lang="ts">
  import Icon from './Icon.svelte';
  import type { DependencyReport, DependencyStatus } from '../lib/types';

  interface Props {
    depReport: DependencyReport | null;
    toolIds?: string[];
    compact?: boolean;
    busyToolId?: string | null;
    errorMessage?: string;
    onUpdateTool: (depId: string) => Promise<void>;
    onUpdateAll?: (depIds: string[]) => Promise<void>;
  }

  let {
    depReport,
    toolIds = ['yt-dlp', 'ffmpeg', 'ffprobe', 'deno'],
    compact = false,
    busyToolId = null,
    errorMessage = '',
    onUpdateTool,
    onUpdateAll,
  }: Props = $props();

  let actionable = $derived.by((): DependencyStatus[] => {
    if (!depReport) return [];
    const allowed = new Set(toolIds);
    return depReport.dependencies.filter(
      (d) => allowed.has(d.id) && (!d.working || d.outdated || d.update_available),
    );
  });

  let primary = $derived(
    actionable.find((d) => !d.working) ??
      actionable.find((d) => d.outdated) ??
      actionable[0] ??
      null,
  );
</script>

{#if primary}
  <div
    class="dep-banner {(!primary.working || primary.outdated) ? 'notice-warn' : 'notice-info'} {compact ? 'dep-banner-compact' : ''}"
    role="region"
    aria-label="External tool update notice"
    aria-live="polite"
  >
    <div style="display: flex; align-items: center; gap: 8px; flex: 1; min-width: 0;">
      <Icon name={!primary.working || primary.outdated ? 'alert' : 'info'} size={15} />
      <div style="min-width: 0;">
        <div style="font-weight: 600; font-size: 12.5px;">
          {#if !primary.installed}
            {primary.name} is not installed
          {:else if !primary.working}
            {primary.name} needs repair
          {:else if primary.outdated}
            {primary.name} is outdated{primary.version ? ` (v${primary.version})` : ''} — update recommended
          {:else}
            {primary.name} update available{primary.latest_version ? ` (v${primary.latest_version})` : ''}
          {/if}
          {#if actionable.length > 1}
            <span class="muted" style="font-weight: 400;"> (+{actionable.length - 1} more)</span>
          {/if}
        </div>
        {#if errorMessage}
          <div style="font-size: 11.5px; color: var(--err); margin-top: 2px;">{errorMessage}</div>
        {:else if !compact}
          <div class="muted" style="font-size: 11.5px;">
            {primary.status_text}. Update directly here without leaving this page.
          </div>
        {/if}
      </div>
    </div>

    <div class="row" style="gap: 6px; flex-shrink: 0;">
      <button
        type="button"
        class="btn btn-primary btn-sm"
        disabled={busyToolId !== null}
        onclick={() => onUpdateTool(primary.id)}
      >
        {#if busyToolId === primary.id}
          Updating…
        {:else if !primary.installed}
          Install {primary.name}
        {:else}
          Update {primary.name}
        {/if}
      </button>
      {#if actionable.length > 1 && onUpdateAll}
        <button
          type="button"
          class="btn btn-sm"
          disabled={busyToolId !== null}
          onclick={() => onUpdateAll(actionable.map((d) => d.id))}
        >
          Update All ({actionable.length})
        </button>
      {/if}
    </div>
  </div>
{/if}
