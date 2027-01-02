<script lang="ts">
  import { relaunch } from '@tauri-apps/plugin-process';
  import Icon from './Icon.svelte';
  import { api } from '../lib/api';
  import { formatBytes, formatTimeShort, isNewerStableSemver } from '../lib/format';
  import type { AppUpdateStatus } from '../lib/types';

  interface Props {
    status: AppUpdateStatus | null;
    repoUrl: string;
    distributionChannel?: 'github' | 'microsoft_store';
    dismissedVersion: string | null;
    onDismissVersion: (version: string) => void;
    onStatusChange: (next: AppUpdateStatus) => void;
  }

  let { status, repoUrl, distributionChannel = 'github', dismissedVersion, onDismissVersion, onStatusChange }: Props = $props();

  let busy = $derived(
    status?.state === 'checking' ||
      status?.state === 'downloading' ||
      status?.state === 'verifying' ||
      status?.state === 'installing',
  );

  let hasValidNewerUpdate = $derived(
    status?.state === 'update_available' &&
      isNewerStableSemver(status.available_version, status.current_version),
  );

  async function checkNow() {
    try {
      const res = await api.checkAppUpdate();
      onStatusChange(res);
    } catch (e) {
      if (status) {
        onStatusChange({ ...status, state: 'failed', error_message: String(e) });
      }
    }
  }

  async function installNow() {
    try {
      const res = await api.installAppUpdate();
      onStatusChange(res);
    } catch (e) {
      if (status) {
        onStatusChange({ ...status, state: 'failed', error_message: String(e) });
      }
    }
  }

  async function cancelDownload() {
    const res = await api.cancelAppUpdate();
    onStatusChange(res);
  }

  async function restartApp() {
    await relaunch();
  }

  function openReleasesPage() {
    api.openExternalUrl(`${repoUrl}/releases/latest`).catch(() => {});
  }
</script>

<div class="panel" style="display: flex; flex-direction: column; gap: 10px;">
  {#if distributionChannel === 'microsoft_store'}
    <div class="section-head" style="margin-bottom: 0;">
      <div>
        <h3 class="section-title">Application Updates</h3>
        <p class="muted" style="margin: 2px 0 0;">
          Intense Media Downloader v{status?.current_version || '7.1.0'} · Microsoft Store edition
        </p>
      </div>
    </div>
    <div class="notice notice-info">
      <Icon name="info" size={14} />
      <div>Updates for this edition are managed automatically by the Microsoft Store. External self-updates are disabled.</div>
    </div>
  {:else}
  <div class="section-head" style="margin-bottom: 0;">
    <div>
      <h3 class="section-title">Application Updates</h3>
      <p class="muted" style="margin: 2px 0 0;">
        Intense Media Downloader v{status?.current_version || '7.1.0'} · GitHub Releases (signed via Tauri updater)
      </p>
    </div>
    <div class="row">
      {#if status?.state === 'downloading' || status?.state === 'verifying'}
        <button class="btn btn-danger btn-sm" onclick={cancelDownload}>Cancel</button>
      {:else if status?.state === 'restart_required'}
        <button class="btn btn-primary btn-sm" onclick={restartApp}>Restart Now</button>
      {:else if hasValidNewerUpdate && status}
        <button class="btn btn-ghost btn-sm" onclick={() => status?.available_version && onDismissVersion(status.available_version)}>
          Skip v{status.available_version}
        </button>
        <button class="btn btn-primary btn-sm" onclick={installNow}>
          <Icon name="download" size={13} /> Download &amp; Install
        </button>
      {:else}
        <button class="btn btn-sm" onclick={checkNow} disabled={busy}>
          <Icon name="refresh" size={13} /> {status?.state === 'checking' ? 'Checking…' : status?.state === 'failed' ? 'Retry Check' : 'Check for Updates'}
        </button>
      {/if}
    </div>
  </div>

  {#if !status || status.state === 'idle'}
    <div class="muted">Click "Check for Updates" to check GitHub Releases for a newer signed version.</div>
  {:else if status.state === 'checking'}
    <div class="notice notice-info">Checking GitHub Releases for updates…</div>
  {:else if status.state === 'no_update' || (status.state === 'update_available' && !hasValidNewerUpdate)}
    <div class="notice notice-ok">
      <Icon name="check" size={14} />
      <div>
        You are up to date (v{status.current_version}).
        {#if status.last_checked_at}<span class="muted"> Checked {formatTimeShort(status.last_checked_at)}.</span>{/if}
      </div>
    </div>
  {:else if hasValidNewerUpdate}
    <div class="notice notice-info" style="flex-direction: column; align-items: stretch; gap: 6px;">
      <div class="row" style="justify-content: space-between;">
        <strong>Update available: v{status.available_version}</strong>
        {#if dismissedVersion === status.available_version}
          <span class="badge">Dismissed</span>
        {/if}
      </div>
      {#if status.release_notes}
        <div class="muted" style="white-space: pre-wrap; max-height: 110px; overflow-y: auto;">{status.release_notes}</div>
      {/if}
    </div>
  {:else if status.state === 'downloading'}
    <div style="display: flex; flex-direction: column; gap: 5px;">
      <div class="row" style="justify-content: space-between;">
        <span>Downloading v{status.available_version || ''}…</span>
        <span class="muted mono">
          {Math.round(status.progress_percent)}% · {formatBytes(status.downloaded_bytes)}{#if status.total_bytes} / {formatBytes(status.total_bytes)}{/if}
        </span>
      </div>
      <div class="progress"><div class="progress-fill active-sheen" style="width: {status.progress_percent}%"></div></div>
    </div>
  {:else if status.state === 'verifying'}
    <div class="notice notice-info">Verifying cryptographic update signature…</div>
  {:else if status.state === 'installing'}
    <div class="notice notice-info">Installing verified update package…</div>
  {:else if status.state === 'restart_required'}
    <div class="notice notice-ok">
      <Icon name="check" size={14} />
      <div>Update installed successfully. Restart Intense Media Downloader to apply the new version.</div>
    </div>
  {:else if status.state === 'failed'}
    <div class="notice notice-err" style="flex-direction: column; align-items: stretch; gap: 8px;">
      <div>{status.error_message || 'Update check failed.'}</div>
      <div class="row">
        <button class="btn btn-sm" onclick={checkNow}>Retry</button>
        <button class="btn btn-sm" onclick={openReleasesPage}>
          <Icon name="external" size={13} /> Open GitHub Releases
        </button>
      </div>
    </div>
  {/if}
  {/if}
</div>
