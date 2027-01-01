<script lang="ts">
  import { relaunch } from '@tauri-apps/plugin-process';
  import Icon from './Icon.svelte';
  import { formatBytes, isNewerStableSemver } from '../lib/format';
  import type { AppUpdateStatus } from '../lib/types';

  interface Props {
    status: AppUpdateStatus | null;
    distributionChannel?: 'github' | 'microsoft_store';
    dismissedVersion: string | null;
    onInstall: () => Promise<void>;
    onCancel: () => Promise<void>;
    onDismiss: (ver: string) => void;
    onRetry: () => Promise<void>;
  }

  let {
    status,
    distributionChannel = 'github',
    dismissedVersion,
    onInstall,
    onCancel,
    onDismiss,
    onRetry,
  }: Props = $props();

  let visible = $derived.by(() => {
    if (distributionChannel === 'microsoft_store' || !status) return false;
    if (['downloading', 'verifying', 'installing', 'restart_required'].includes(status.state)) {
      return true;
    }
    if (
      status.state === 'update_available' &&
      isNewerStableSemver(status.available_version, status.current_version) &&
      status.available_version !== dismissedVersion
    ) {
      return true;
    }
    if (status.state === 'failed' && status.available_version) {
      return true;
    }
    return false;
  });
</script>

{#if visible && status}
  <div class="app-update-bar" role="region" aria-label="Application update" aria-live="polite">
    <div style="display: flex; align-items: center; gap: 10px; flex: 1; min-width: 0;">
      <Icon name={status.state === 'failed' ? 'alert' : 'arrow-up'} size={15} />
      <div style="min-width: 0; flex: 1;">
        {#if status.state === 'update_available'}
          <div style="font-weight: 600; font-size: 12.5px;">
            App update available: v{status.current_version} → v{status.available_version}
          </div>
          {#if status.release_notes}
            <div class="muted" style="font-size: 11px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">
              {status.release_notes.split(/\r?\n/)[0]}
            </div>
          {/if}
        {:else if status.state === 'downloading'}
          <div class="row" style="justify-content: space-between; font-size: 12px;">
            <span>Downloading app update v{status.available_version || ''}…</span>
            <span class="mono muted">
              {Math.round(status.progress_percent)}% · {formatBytes(status.downloaded_bytes)}{#if status.total_bytes} / {formatBytes(status.total_bytes)}{/if}
            </span>
          </div>
          <div class="progress" style="margin-top: 4px; height: 5px;">
            <div class="progress-fill active-sheen" style="width: {status.progress_percent}%"></div>
          </div>
        {:else if status.state === 'verifying'}
          <span style="font-size: 12px;">Verifying update signature…</span>
        {:else if status.state === 'installing'}
          <span style="font-size: 12px;">Installing app update quietly…</span>
        {:else if status.state === 'restart_required'}
          <span style="font-size: 12px; font-weight: 600;">
            Update installed — restart to launch v{status.available_version || ''} in the foreground.
          </span>
        {:else if status.state === 'failed'}
          <span style="font-size: 12px; color: var(--err);">
            App update failed: {status.error_message || 'Unknown error'}
          </span>
        {/if}
      </div>
    </div>

    <div class="row" style="gap: 6px; flex-shrink: 0;">
      {#if status.state === 'update_available'}
        <button type="button" class="btn btn-primary btn-sm" onclick={onInstall}>
          Download &amp; Install
        </button>
        {#if status.available_version}
          <button type="button" class="btn btn-ghost btn-sm" onclick={() => onDismiss(status.available_version!)}>
            Later
          </button>
        {/if}
      {:else if status.state === 'downloading' || status.state === 'verifying'}
        <button type="button" class="btn btn-danger btn-sm" onclick={onCancel}>Cancel</button>
      {:else if status.state === 'restart_required'}
        <button type="button" class="btn btn-primary btn-sm" onclick={() => relaunch()}>Restart Now</button>
      {:else if status.state === 'failed'}
        <button type="button" class="btn btn-sm" onclick={onRetry}>Retry</button>
      {/if}
    </div>
  </div>
{/if}
