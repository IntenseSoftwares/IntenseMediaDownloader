<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import CustomSelect from '../components/CustomSelect.svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import { formatBytes, formatDuration, statusLabel } from '../lib/format';
  import type { DirectDownloadJob, DirectInspectResult, TransferQueueItem } from '../lib/types';

  interface Props {
    defaultDir: string;
    downloads: DirectDownloadJob[];
    onRefresh: () => void;
    incomingUrl?: string;
    onClearIncoming?: () => void;
    onNavigateDownloads?: () => void;
    onStartTutorial?: () => void;
    onSendToDevice?: (items: TransferQueueItem[], sourceLabel: string) => void;
  }

  let { defaultDir, downloads, onRefresh, incomingUrl = '', onClearIncoming, onNavigateDownloads, onStartTutorial, onSendToDevice }: Props = $props();

  let inputText = $state('');
  let destDir = $state('');
  let filenameOverride = $state('');
  let selectedVariantIdx = $state<number>(0);
  let inspected = $state<DirectInspectResult | null>(null);
  let busy = $state(false);
  let errorMsg = $state('');
  let feedback = $state('');
  let selectedIds = $state<Set<string>>(new Set());
  let confirmAction = $state<{
    title: string;
    message: string;
    confirmLabel: string;
    run: () => Promise<void>;
  } | null>(null);

  $effect(() => {
    if (!destDir) destDir = defaultDir;
  });

  $effect(() => {
    if (incomingUrl) {
      inputText = incomingUrl;
      onClearIncoming?.();
    }
  });

  let activeCount = $derived(downloads.filter((d) => d.status === 'downloading').length);
  let selectable = $derived(downloads.filter((d) => d.status !== 'downloading'));
  let allSelected = $derived(selectable.length > 0 && selectable.every((d) => selectedIds.has(d.id)));

  async function pickDest() {
    const picked = await open({ directory: true, defaultPath: destDir || defaultDir });
    if (typeof picked === 'string') destDir = picked;
  }

  async function pasteDirectUrl() {
    errorMsg = '';
    feedback = '';
    try {
      const txt = (await api.readClipboardText())?.trim() ?? '';
      if (!txt) {
        feedback = 'Clipboard is empty or does not contain plain text.';
        return;
      }
      inputText = txt;
      feedback = 'Pasted URL from clipboard. Click Inspect URL or Download.';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function pickLocalM3u8() {
    const picked = await open({
      filters: [{ name: 'HLS Playlist', extensions: ['m3u8', 'm3u'] }],
    });
    if (typeof picked === 'string') {
      inputText = picked;
      await inspectFirst();
    }
  }

  async function inspectFirst() {
    const first = inputText.split(/\r?\n/).map((l) => l.trim()).filter(Boolean)[0];
    if (!first) {
      errorMsg = 'Enter an .m3u8 playlist URL, local .m3u8 file, or direct HTTP file URL.';
      return;
    }
    busy = true;
    errorMsg = '';
    feedback = '';
    inspected = null;
    try {
      const res = await api.directInspectUrl(first);
      inspected = res;
      filenameOverride = res.filename;
      selectedVariantIdx = 0;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }

  async function startDownloads() {
    const lines = inputText.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
    if (lines.length === 0) {
      errorMsg = 'Paste one or more URLs first.';
      return;
    }
    busy = true;
    errorMsg = '';
    feedback = '';
    let started = 0;
    try {
      if (lines.length === 1 && inspected && inspected.url === lines[0]) {
        if (inspected.kind === 'encrypted_unsupported') {
          errorMsg = inspected.error || 'DRM-protected streams are not supported.';
          return;
        }
        await api.directEnqueue(
          inspected.url,
          destDir || defaultDir,
          inspected.variants.length > 0 ? selectedVariantIdx : null,
          filenameOverride.trim() || null,
        );
        started = 1;
        inspected = null;
      } else {
        for (const u of lines) {
          await api.directEnqueue(u, destDir || defaultDir, null, null);
          started++;
        }
      }
      if (started > 0) {
        feedback = `Queued ${started} download(s).`;
        inputText = '';
        filenameOverride = '';
        onRefresh();
      }
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }

  function toggleOne(id: string) {
    const next = new Set(selectedIds);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    selectedIds = next;
  }

  function toggleAll(checked: boolean) {
    selectedIds = checked ? new Set(selectable.map((d) => d.id)) : new Set();
  }

  function askClearHistory() {
    const removable = downloads.filter((d) => ['completed', 'failed', 'cancelled'].includes(d.status)).length;
    if (removable === 0) return;
    confirmAction = {
      title: 'Clear Direct Download History',
      message: `Clear ${removable} completed, failed, or cancelled record(s)?`,
      confirmLabel: `Clear ${removable}`,
      run: async () => {
        const n = await api.directClearHistory();
        selectedIds = new Set();
        feedback = `Cleared ${n} record(s). Downloaded files on disk were preserved.`;
        onRefresh();
      },
    };
  }
</script>

<div class="page-header" data-tour="m3u8-header">
  <div>
    <h1 class="page-title">M3U8 &amp; Direct</h1>
    <p class="page-subtitle">Streamed HTTP files and HLS (.m3u8) playlists via FFmpeg — {downloads.length} item(s), {activeCount} active</p>
  </div>
  <div class="row">
    {#if onStartTutorial}
      <button class="btn btn-ghost btn-sm" onclick={onStartTutorial} title="Open M3U8 &amp; Direct tutorial">
        <Icon name="help" size={14} /> Tutorial
      </button>
    {/if}
    {#if onNavigateDownloads}
      <button class="btn btn-sm" onclick={onNavigateDownloads}>
        <Icon name="download" size={14} /> Manage in Downloads
      </button>
    {/if}
    <button class="btn" onclick={askClearHistory}>Clear History</button>
    <button class="btn" onclick={onRefresh}><Icon name="refresh" size={14} /> Refresh</button>
  </div>
</div>

<div class="page-body">
  <section class="panel" data-tour="m3u8-input" style="display: flex; flex-direction: column; gap: 12px;">
    <div class="section-head" style="margin-bottom: 0;">
      <h2 class="section-title">Download URLs (.m3u8, .mp4, .mkv, .mp3, .flac, .zip, .pdf, images…)</h2>
      <div class="row" data-tour="m3u8-input-actions">
        <button class="btn btn-sm" onclick={pasteDirectUrl} title="Paste URL from clipboard">
          <Icon name="paste" size={13} /> Paste
        </button>
        <button class="btn btn-sm" onclick={pickLocalM3u8}><Icon name="file" size={13} /> Open Local .m3u8</button>
      </div>
    </div>

    <textarea
      class="textarea"
      bind:value={inputText}
      placeholder={'Paste one or more direct HTTP/HTTPS or HLS .m3u8 URLs (one per line):\nhttps://example.org/media/stream.m3u8\nhttps://example.org/archive/release.zip'}
      aria-label="Direct and M3U8 URLs"
    ></textarea>

    <div class="grid-3" data-tour="m3u8-output-opts">
      <div class="field" style="grid-column: span 2;">
        <span class="field-label">Destination Folder</span>
        <div class="row">
          <input class="input" value={destDir} readonly />
          <button class="btn" onclick={pickDest}><Icon name="folder" size={14} /> Browse</button>
        </div>
      </div>
      <div class="field">
        <span class="field-label">Filename Override (single URL)</span>
        <input class="input" bind:value={filenameOverride} placeholder="Auto-detect from server" />
      </div>
    </div>

    <div class="row" style="justify-content: space-between;">
      <span class="muted">Authorized resources only. DRM-protected streams and access controls are never bypassed.</span>
      <div class="row">
        {#if onSendToDevice}
          <button
            class="btn"
            disabled={!inputText.trim()}
            onclick={() => {
              const items: TransferQueueItem[] = inputText
                .split(/\r?\n/)
                .map((l) => l.trim())
                .filter((l) => /^https?:\/\//i.test(l))
                .map((u, i) => ({ item_id: `m3u8_${i}`, url: u, mode: 'video', client_category_hint: 'm3u8' }));
              onSendToDevice?.(items, 'M3U8 & Direct');
            }}
          >
            <Icon name="devices" size={14} /> Send to Device
          </button>
        {/if}
        <button class="btn" data-tour="m3u8-inspect-btn" onclick={inspectFirst} disabled={busy || !inputText.trim()}>
          <Icon name="search" size={14} /> Inspect URL
        </button>
        <button class="btn btn-primary" onclick={startDownloads} disabled={busy || !inputText.trim()}>
          <Icon name="download" size={14} /> Download
        </button>
      </div>
    </div>

    {#if errorMsg}
      <div class="notice notice-err">{errorMsg}</div>
    {/if}
    {#if feedback}
      <div class="notice notice-ok">{feedback}</div>
    {/if}
  </section>

  {#if inspected}
    <section class="panel" style="display: flex; flex-direction: column; gap: 10px;">
      <div class="section-head" style="margin-bottom: 0;">
        <div class="row-wrap">
          <span class="badge badge-accent">{inspected.kind === 'direct' ? 'Direct File' : inspected.kind === 'hls_master' ? 'HLS Master' : inspected.kind === 'hls_media' ? 'HLS Stream' : 'Unsupported'}</span>
          <strong>{inspected.filename}</strong>
          {#if inspected.content_type}<span class="muted mono">{inspected.content_type}</span>{/if}
          {#if inspected.content_length}<span class="badge">{formatBytes(inspected.content_length)}</span>{/if}
          {#if inspected.accepts_ranges}<span class="badge badge-ok">Resumable</span>{/if}
          {#if inspected.total_duration_seconds}<span class="badge">{formatDuration(inspected.total_duration_seconds)}</span>{/if}
          {#if inspected.is_live}<span class="badge badge-warn">LIVE</span>{/if}
        </div>
        <button type="button" class="btn btn-ghost btn-sm" aria-label="Close stream preview" onclick={() => (inspected = null)}><Icon name="x" size={13} /></button>
      </div>

      {#if inspected.error}
        <div class="notice notice-err">{inspected.error}</div>
      {/if}
      {#each inspected.warnings as w}
        <div class="notice notice-warn">{w}</div>
      {/each}

      {#if inspected.variants.length > 0}
        <div class="field">
          <span class="field-label">HLS Variant / Resolution</span>
          <CustomSelect
            value={String(selectedVariantIdx)}
            ariaLabel="HLS variant"
            options={inspected.variants.map((v) => ({
              value: String(v.index),
              label: `${v.label}${v.codecs ? ` · ${v.codecs}` : ''}`,
            }))}
            onChange={(v) => (selectedVariantIdx = Number(v))}
          />
        </div>
      {/if}

      {#if inspected.audio_renditions.length > 0 || inspected.subtitle_renditions.length > 0}
        <div class="muted">
          {#if inspected.audio_renditions.length > 0}Audio tracks: {inspected.audio_renditions.join(', ')}{/if}
          {#if inspected.audio_renditions.length > 0 && inspected.subtitle_renditions.length > 0} · {/if}
          {#if inspected.subtitle_renditions.length > 0}Subtitles: {inspected.subtitle_renditions.join(', ')}{/if}
        </div>
      {/if}
    </section>
  {/if}

  {#if selectedIds.size > 0}
    <div class="bulk-bar">
      <span style="font-weight: 500;">{selectedIds.size} selected</span>
      <div class="row">
        <button class="btn btn-sm" onclick={() => (selectedIds = new Set())}>Clear Selection</button>
        <button
          class="btn btn-danger btn-sm"
          onclick={async () => {
            await api.directRemoveBulk(Array.from(selectedIds));
            selectedIds = new Set();
            onRefresh();
          }}
        >
          Remove Selected ({selectedIds.size})
        </button>
      </div>
    </div>
  {/if}

  <div data-tour="m3u8-queue-section">
  {#if downloads.length === 0}
    <div class="empty-state">
      <h3>No direct or HLS downloads yet</h3>
      <p>Inspect or paste any supported direct file URL or .m3u8 playlist above.</p>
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
                disabled={selectable.length === 0}
                onchange={(e) => toggleAll((e.currentTarget as HTMLInputElement).checked)}
                aria-label="Select all direct downloads"
              />
            </th>
            <th>Filename</th>
            <th>Type</th>
            <th>Size</th>
            <th>Progress</th>
            <th>Speed / ETA</th>
            <th>Status</th>
            <th>Actions</th>
          </tr>
        </thead>
        <tbody>
          {#each downloads as d (d.id)}
            <tr class:selected={selectedIds.has(d.id)}>
              <td>
                <input
                  class="row-check"
                  type="checkbox"
                  checked={selectedIds.has(d.id)}
                  disabled={d.status === 'downloading'}
                  onchange={() => toggleOne(d.id)}
                />
              </td>
              <td class="cell-truncate" title={d.url}>
                <div style="font-weight: 500;">{d.filename}</div>
                {#if d.variant_label}<div class="muted">{d.variant_label}</div>{/if}
              </td>
              <td><span class="badge">{d.kind === 'hls' ? 'HLS' : 'Direct'}</span></td>
              <td class="muted" style="white-space: nowrap;">
                {formatBytes(d.downloaded_bytes)}{#if d.total_bytes} / {formatBytes(d.total_bytes)}{/if}
              </td>
              <td style="width: 140px;">
                <div class="progress">
                  <div
                    class="progress-fill {d.status === 'downloading' ? 'active-sheen' : d.status === 'completed' ? 'ok' : d.status === 'failed' ? 'err' : ''}"
                    style="width: {d.progress_percent}%"
                  ></div>
                </div>
                <div class="muted" style="font-size: 11px; margin-top: 2px;">{d.is_live && d.status === 'downloading' ? 'Recording live' : `${Math.round(d.progress_percent)}%`}</div>
              </td>
              <td class="muted" style="white-space: nowrap;">
                {d.speed_text || '—'}{#if d.eta_text} · {d.eta_text}{/if}
              </td>
              <td>
                <span class="badge {d.status === 'completed' ? 'badge-ok' : d.status === 'failed' ? 'badge-err' : d.status === 'downloading' ? 'badge-info' : 'badge-warn'}">
                  {statusLabel(d.status)}
                </span>
              </td>
              <td>
                <div class="row" style="gap: 3px;">
                  {#if d.status === 'downloading'}
                    {#if d.kind === 'direct' && d.accepts_ranges}
                      <button type="button" class="btn btn-ghost btn-sm" title="Pause" aria-label="Pause download" onclick={() => api.directPause(d.id)}><Icon name="pause" size={13} /></button>
                    {/if}
                    <button type="button" class="btn btn-ghost btn-sm" title={d.is_live ? 'Stop & Save' : 'Cancel'} aria-label={d.is_live ? 'Stop and save stream' : 'Cancel download'} onclick={() => api.directCancel(d.id)}><Icon name="x" size={13} /></button>
                  {:else}
                    {#if ['failed', 'paused', 'cancelled'].includes(d.status)}
                      <button class="btn btn-sm" onclick={() => api.directRetry(d.id)}>
                        {d.status === 'paused' ? 'Resume' : 'Retry'}
                      </button>
                    {/if}
                    {#if d.output_path}
                      <button type="button" class="btn btn-ghost btn-sm" title="Open File Location" aria-label="Open file location" onclick={() => api.openFolder(d.output_path || d.destination_dir)}><Icon name="folder" size={13} /></button>
                    {/if}
                    <button type="button" class="btn btn-ghost btn-sm" title="Remove record" aria-label="Remove download record" onclick={() => api.directRemoveBulk([d.id]).then(onRefresh)}><Icon name="trash" size={13} /></button>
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
</div>

{#if confirmAction}
  <ConfirmDialog
    title={confirmAction.title}
    message={confirmAction.message}
    detail="Only download history records are removed. Saved files on disk are kept untouched."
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
