<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import CustomSelect from '../components/CustomSelect.svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import { executeDirectAudioDownload } from '../lib/directDownload';
  import {
    formatBytes,
    formatDuration,
    jobOverallStatus,
    providerLabel,
    resourceTypeLabel,
    statusLabel,
  } from '../lib/format';
  import type {
    AppSettings,
    DownloadMode,
    ParsedInput,
    PreviewResult,
    TrackJob,
    TransferQueueItem,
  } from '../lib/types';

  interface Props {
    settings: AppSettings;
    recentJobs: TrackJob[];
    incomingInput?: string;
    onClearIncoming?: () => void;
    onSettingsChange: (next: AppSettings) => Promise<void>;
    onQueued: (sessionId: string) => void;
    onNavigateDownloads: () => void;
    onStartTutorial?: () => void;
    onSendToDevice?: (items: TransferQueueItem[], sourceLabel: string) => void;
  }

  let {
    settings,
    recentJobs,
    incomingInput = '',
    onClearIncoming,
    onSettingsChange,
    onQueued,
    onNavigateDownloads,
    onStartTutorial,
    onSendToDevice,
  }: Props = $props();

  let inputText = $state('');
  let mode = $state<DownloadMode>('audio');
  let modeInitialized = false;
  $effect(() => {
    if (!modeInitialized) {
      mode = settings.default_mode;
      modeInitialized = true;
    }
  });
  $effect(() => {
    if (incomingInput) {
      inputText = inputText.trim() ? `${inputText.trim()}\n${incomingInput}` : incomingInput;
      onClearIncoming?.();
    }
  });

  let classified = $state<ParsedInput[]>([]);
  let preview = $state<PreviewResult | null>(null);
  let selectedTrackIdxs = $state<Set<number>>(new Set());
  let selectedPlaylistIds = $state<Set<string>>(new Set());
  let selectedFormatId = $state<string>('');
  let resolving = $state(false);
  let queueing = $state(false);
  let directQueueing = $state(false);
  let brokenRecentThumbs = $state<Set<string>>(new Set());
  let errorMsg = $state('');
  let statusMsg = $state('');

  function markRecentThumbBroken(jobId: string) {
    if (brokenRecentThumbs.has(jobId)) return;
    const next = new Set(brokenRecentThumbs);
    next.add(jobId);
    brokenRecentThumbs = next;
  }

  // Live classification as user types/pastes
  let classifyTimer: ReturnType<typeof setTimeout> | null = null;
  $effect(() => {
    const raw = inputText;
    const m = mode;
    if (classifyTimer) clearTimeout(classifyTimer);
    if (!raw.trim()) {
      classified = [];
      return;
    }
    classifyTimer = setTimeout(async () => {
      try {
        classified = await api.classifyInputs(raw, m);
      } catch {
        classified = [];
      }
    }, 180);
  });

  async function setMode(nextMode: DownloadMode) {
    mode = nextMode;
    preview = null;
    errorMsg = '';
    if (inputText.trim()) {
      classified = await api.classifyInputs(inputText, nextMode);
    }
  }

  async function browseOutputDir() {
    const selected = await open({ directory: true, defaultPath: settings.output_dir });
    if (typeof selected === 'string') {
      const recent = [selected, ...(settings.recent_output_dirs || []).filter((d) => d !== selected)].slice(0, 8);
      await onSettingsChange({ ...settings, output_dir: selected, recent_output_dirs: recent });
    }
  }

  async function selectRecentDir(dir: string) {
    if (!dir || dir === settings.output_dir) return;
    const recent = [dir, ...(settings.recent_output_dirs || []).filter((d) => d !== dir)].slice(0, 8);
    await onSettingsChange({ ...settings, output_dir: dir, recent_output_dirs: recent });
  }

  async function pasteFromClipboard() {
    errorMsg = '';
    statusMsg = '';
    try {
      const txt = (await api.readClipboardText())?.trim() ?? '';
      if (!txt) {
        statusMsg = 'Clipboard is empty or does not contain plain text.';
        return;
      }
      const parsedList = await api.classifyInputs(txt, mode);
      const hasValid = parsedList.some((p) => p.is_valid);
      inputText = txt;
      if (hasValid) {
        statusMsg = 'Imported link from clipboard. Review and click Preview or Add to Queue.';
      } else {
        errorMsg = 'Pasted text was not recognized as a supported Spotify, YouTube, or media URL.';
      }
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function importLocalPlaylist() {
    const selected = await open({
      multiple: true,
      filters: [{ name: 'Playlists & Manifests', extensions: ['json', 'csv', 'm3u', 'm3u8'] }],
    });
    if (!selected) return;
    const paths = Array.isArray(selected) ? selected : [selected];
    const next = [inputText.trim(), ...paths].filter(Boolean).join('\n');
    inputText = next;
  }

  async function handlePreview(channelTab?: string | null) {
    const lines = inputText.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
    if (lines.length === 0) {
      errorMsg = 'Paste a Spotify link, YouTube link, channel URL, playlist file, or search query.';
      return;
    }
    resolving = true;
    errorMsg = '';
    statusMsg = '';
    preview = null;
    try {
      const res = await api.resolvePreview(lines[0], mode, channelTab ?? null, false);
      preview = res;
      selectedTrackIdxs = new Set(res.collection.tracks.map((_, i) => i));
      selectedPlaylistIds = new Set(res.collection.sub_playlists.map((p) => p.playlist_id));
      selectedFormatId = '';
    } catch (e) {
      errorMsg = String(e);
    } finally {
      resolving = false;
    }
  }

  async function handleQuickQueue() {
    if (resolving || queueing || directQueueing) return;
    const lines = inputText.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
    if (lines.length === 0) {
      errorMsg = 'Paste one or more URLs first.';
      return;
    }

    // If single preview is already loaded and matches current mode, queue directly with selections
    if (preview && lines.length === 1 && !preview.mode_mismatch_message) {
      await queueFromPreview();
      return;
    }

    queueing = true;
    errorMsg = '';
    statusMsg = '';
    let queuedCount = 0;
    let lastSessionId = '';
    try {
      for (const line of lines) {
        const res = await api.resolvePreview(line, mode, null, false);
        if (res.mode_mismatch_message) {
          errorMsg = res.mode_mismatch_message;
          continue;
        }
        const manifest = await api.queueCollection(res.collection, null, null, null);
        queuedCount++;
        lastSessionId = manifest.session_id;
      }
      if (queuedCount > 0) {
        statusMsg = `Queued ${queuedCount} item(s).`;
        onQueued(lastSessionId);
        onNavigateDownloads();
      }
    } catch (e) {
      errorMsg = String(e);
    } finally {
      queueing = false;
    }
  }

  async function handleDirectDownload() {
    if (mode !== 'audio' || resolving || queueing || directQueueing) return;
    directQueueing = true;
    errorMsg = '';
    statusMsg = '';
    try {
      const outcome = await executeDirectAudioDownload(inputText, mode, api.queueDirectAudio);
      statusMsg = outcome.statusMsg;
      errorMsg = outcome.errorMsg;
      if (outcome.lastSessionId) {
        onQueued(outcome.lastSessionId);
      }
      if (outcome.shouldNavigateDownloads) {
        onNavigateDownloads();
      }
    } catch (e) {
      errorMsg = String(e);
    } finally {
      directQueueing = false;
    }
  }

  async function queueFromPreview() {
    if (!preview || preview.mode_mismatch_message) return;
    queueing = true;
    errorMsg = '';
    try {
      const idxs =
        preview.collection.tracks.length > 0 ? Array.from(selectedTrackIdxs).sort((a, b) => a - b) : null;
      const plIds =
        preview.collection.sub_playlists.length > 0 ? Array.from(selectedPlaylistIds) : null;
      const manifest = await api.queueCollection(
        preview.collection,
        idxs,
        plIds,
        selectedFormatId || null,
      );
      statusMsg = `Queued "${manifest.collection.name}" (${manifest.jobs.length} job(s)).`;
      onQueued(manifest.session_id);
      onNavigateDownloads();
    } catch (e) {
      errorMsg = String(e);
    } finally {
      queueing = false;
    }
  }

  function toggleTrack(idx: number) {
    const next = new Set(selectedTrackIdxs);
    if (next.has(idx)) next.delete(idx);
    else next.add(idx);
    selectedTrackIdxs = next;
  }

  function togglePlaylist(pid: string) {
    const next = new Set(selectedPlaylistIds);
    if (next.has(pid)) next.delete(pid);
    else next.add(pid);
    selectedPlaylistIds = next;
  }

  function selectAllTracks(checked: boolean) {
    if (!preview) return;
    selectedTrackIdxs = checked ? new Set(preview.collection.tracks.map((_, i) => i)) : new Set();
  }

  function selectAllPlaylists(checked: boolean) {
    if (!preview) return;
    selectedPlaylistIds = checked
      ? new Set(preview.collection.sub_playlists.map((p) => p.playlist_id))
      : new Set();
  }

  async function updateAudioFormat(fmt: string) {
    await onSettingsChange({ ...settings, audio_format: fmt });
  }
  async function updateVideoRes(res: string) {
    await onSettingsChange({ ...settings, video_resolution: res });
  }
  async function updateVideoContainer(container: string) {
    await onSettingsChange({ ...settings, video_container: container });
  }
  async function updateBitrate(br: string) {
    await onSettingsChange({ ...settings, bitrate_kbps: parseInt(br, 10) || 320 });
  }

  let videoOnlyFormats = $derived(preview?.available_formats.filter((f) => !f.is_audio_only) ?? []);
</script>

<div class="page-header" data-tour="mv-header">
  <div>
    <h1 class="page-title">Music &amp; Video</h1>
    <p class="page-subtitle">Download music and videos from Spotify, YouTube and YouTube Music.</p>
  </div>
  <div class="row">
    {#if onStartTutorial}
      <button class="btn btn-ghost btn-sm" onclick={onStartTutorial} title="Open Music &amp; Video tutorial">
        <Icon name="help" size={14} /> Tutorial
      </button>
    {/if}
    <div class="segmented" role="group" aria-label="Download mode" data-tour="mv-mode-toggle">
      <button class:active={mode === 'audio'} onclick={() => setMode('audio')}>
        <Icon name="audio" size={14} /> Audio
      </button>
      <button class:active={mode === 'video'} onclick={() => setMode('video')}>
        <Icon name="video" size={14} /> Video
      </button>
    </div>
  </div>
</div>

<div class="page-body">
  <!-- Primary Input Panel -->
  <section class="panel" style="display: flex; flex-direction: column; gap: 12px;">
    <div class="section-head" style="margin-bottom: 0;">
      <h2 class="section-title">
        {mode === 'audio' ? 'Audio Links (YouTube Music routing & Spotify)' : 'Video Links (Regular YouTube)'}
      </h2>
      <div class="row" data-tour="mv-secondary-inputs">
        <button class="btn btn-sm" onclick={pasteFromClipboard} title="Paste URL from clipboard">
          <Icon name="paste" size={13} /> Paste
        </button>
        <button class="btn btn-sm" onclick={importLocalPlaylist}>
          <Icon name="file" size={13} /> Import List
        </button>
        {#if inputText}
          <button class="btn btn-ghost btn-sm" onclick={() => { inputText = ''; preview = null; errorMsg = ''; }}>
            Clear
          </button>
        {/if}
      </div>
    </div>

    <textarea
      class="textarea"
      data-tour="mv-link-input"
      bind:value={inputText}
      placeholder={mode === 'audio'
        ? 'Paste one or more URLs per line:\nhttps://music.youtube.com/playlist?list=...\nhttps://www.youtube.com/@ChannelName/releases\nhttps://open.spotify.com/album/... or spotify:playlist:...'
        : 'Paste one or more regular YouTube URLs per line:\nhttps://www.youtube.com/watch?v=...\nhttps://www.youtube.com/playlist?list=...\nhttps://www.youtube.com/@ChannelName/videos'}
      aria-label="Media URLs input"
    ></textarea>

    <!-- Live Input Classification Strip -->
    {#if classified.length > 0}
      <div class="row-wrap" style="gap: 6px;">
        {#each classified.slice(0, 6) as item}
          <span class="badge {item.warnings.length > 0 ? 'badge-warn' : item.is_valid ? 'badge-info' : 'badge-err'}">
            {providerLabel(item.provider)} · {resourceTypeLabel(item.resource_type)}
            {#if item.provider === 'youtube_music' && mode === 'audio'}
              (Music host)
            {/if}
          </span>
        {/each}
        {#if classified.length > 6}
          <span class="muted">+{classified.length - 6} more</span>
        {/if}
      </div>
      {#if classified.some((c) => c.warnings.length > 0)}
        <div class="notice notice-warn">
          <Icon name="alert" size={15} />
          <div>{classified.find((c) => c.warnings.length > 0)?.warnings[0]}</div>
        </div>
      {/if}
    {/if}

    <!-- Compact Mode-specific Options + Destination -->
    <div class="grid-4" data-tour="mv-output-settings">
      <div class="field" style="grid-column: span 2;">
        <span class="field-label">Output location</span>
        <div class="row">
          {#if (settings.recent_output_dirs || []).length > 1}
            <CustomSelect
              value={settings.output_dir}
              flex="1"
              ariaLabel="Output directory"
              options={settings.recent_output_dirs.map((dir) => ({ value: dir, label: dir }))}
              onChange={(v) => selectRecentDir(v)}
            />
          {:else}
            <input class="input" value={settings.output_dir} readonly aria-label="Output directory" />
          {/if}
          <button type="button" class="btn" title="Open output folder" aria-label="Open output folder" onclick={() => api.openFolder(settings.output_dir)}>
            <Icon name="external" size={14} />
          </button>
          <button class="btn" onclick={browseOutputDir}><Icon name="folder" size={14} /> Browse</button>
        </div>
      </div>

      {#if mode === 'audio'}
        <div class="field">
          <span class="field-label">Format</span>
          <CustomSelect
            value={settings.audio_format}
            ariaLabel="Audio output format"
            options={[
              { value: 'mp3', label: 'MP3' },
              { value: 'm4a', label: 'M4A' },
              { value: 'aac', label: 'AAC' },
              { value: 'opus', label: 'OPUS' },
              { value: 'flac', label: 'FLAC' },
              { value: 'wav', label: 'WAV' },
            ]}
            onChange={(v) => updateAudioFormat(v)}
          />
        </div>
        <div class="field">
          <span class="field-label">Bitrate</span>
          <CustomSelect
            value={String(settings.bitrate_kbps)}
            ariaLabel="Audio bitrate"
            disabled={['flac', 'wav'].includes(settings.audio_format)}
            options={[
              { value: '320', label: '320 kbps' },
              { value: '256', label: '256 kbps' },
              { value: '192', label: '192 kbps' },
              { value: '128', label: '128 kbps' },
              { value: '96', label: '96 kbps' },
              { value: '64', label: '64 kbps' },
            ]}
            onChange={(v) => updateBitrate(v)}
          />
        </div>
      {:else}
        <div class="field">
          <span class="field-label">Max Resolution</span>
          <CustomSelect
            value={settings.video_resolution}
            ariaLabel="Maximum video resolution"
            options={[
              { value: 'best', label: 'Best Available' },
              { value: '2160', label: '2160p (4K)' },
              { value: '1440', label: '1440p (2K)' },
              { value: '1080', label: '1080p (Full HD)' },
              { value: '720', label: '720p (HD)' },
              { value: '480', label: '480p' },
              { value: '360', label: '360p' },
            ]}
            onChange={(v) => updateVideoRes(v)}
          />
        </div>
        <div class="field">
          <span class="field-label">Container</span>
          <CustomSelect
            value={settings.video_container}
            ariaLabel="Video container format"
            options={[
              { value: 'mp4', label: 'MP4 (recommended)' },
              { value: 'mkv', label: 'MKV' },
              { value: 'webm', label: 'WebM' },
            ]}
            onChange={(v) => updateVideoContainer(v)}
          />
        </div>
      {/if}
    </div>

    <div class="row" style="justify-content: flex-end;" data-tour="mv-action-buttons">
      {#if onSendToDevice}
        <button
          class="btn"
          onclick={() => {
            const urls = inputText
              .split(/\r?\n/)
              .map((l) => l.trim())
              .filter((l) => /^https?:\/\//i.test(l));
            const items: TransferQueueItem[] = (preview?.collection?.tracks?.length
              ? preview.collection.tracks
                  .filter((t) => !!t.source_url && /^https?:\/\//i.test(t.source_url))
                  .map((t, i) => ({
                    item_id: `mv_${i}`,
                    url: t.source_url!,
                    title: t.title,
                    mode,
                    output_format: mode === 'audio' ? settings.audio_format : settings.video_container,
                    quality_hint: mode === 'audio' ? String(settings.bitrate_kbps) : settings.video_resolution,
                    collection_name: preview?.collection?.name ?? null,
                    client_category_hint: 'music_video',
                  }))
              : urls.map((u, i) => ({
                  item_id: `mv_${i}`,
                  url: u,
                  mode,
                  output_format: mode === 'audio' ? settings.audio_format : settings.video_container,
                  quality_hint: mode === 'audio' ? String(settings.bitrate_kbps) : settings.video_resolution,
                  client_category_hint: 'music_video',
                })));
            onSendToDevice?.(items, 'Music & Video');
          }}
          disabled={!inputText.trim() && !preview?.collection?.tracks?.length}
        >
          <Icon name="devices" size={14} /> Send to Device
        </button>
      {/if}
      <button class="btn" data-tour="mv-preview-btn" onclick={() => handlePreview(null)} disabled={resolving || queueing || directQueueing || !inputText.trim()}>
        <Icon name="search" size={14} /> {resolving ? 'Inspecting…' : 'Preview'}
      </button>
      {#if mode === 'audio'}
        <button
          class="btn"
          data-tour="mv-direct-download-btn"
          onclick={handleDirectDownload}
          disabled={resolving || queueing || directQueueing || !inputText.trim()}
          title="Download audio directly from the exact submitted URL(s), bypassing song matching, saved matches, and preview"
          aria-label="Direct Download audio from exact URL"
        >
          <Icon name="link" size={14} /> {directQueueing ? 'Inspecting metadata…' : 'Direct Download'}
        </button>
      {/if}
      <button class="btn btn-primary" data-tour="mv-queue-btn" onclick={handleQuickQueue} disabled={resolving || queueing || directQueueing || !inputText.trim()}>
        <Icon name="download" size={14} /> {queueing ? 'Queueing…' : 'Add to Queue'}
      </button>
    </div>

    {#if errorMsg}
      <div class="notice notice-err" style="white-space: pre-line;">{errorMsg}</div>
    {/if}
    {#if statusMsg}
      <div class="notice notice-ok">{statusMsg}</div>
    {/if}
  </section>

  <!-- Metadata Preview Panel -->
  {#if preview}
    <section class="panel" data-tour="mv-preview-area" style="display: flex; flex-direction: column; gap: 12px;">
      <div class="preview-hero">
        {#if preview.collection.channel_artwork_url || preview.collection.artwork_url}
          <img
            class="preview-art"
            src={preview.collection.channel_artwork_url || preview.collection.artwork_url}
            alt={preview.collection.name}
          />
        {:else}
          <div class="preview-art-placeholder"><Icon name={mode === 'audio' ? 'audio' : 'video'} size={28} /></div>
        {/if}
        <div style="flex: 1; min-width: 0;">
          <div class="row-wrap" style="margin-bottom: 4px;">
            <span class="badge badge-accent">{providerLabel(preview.collection.source_provider)}</span>
            <span class="badge">{resourceTypeLabel(preview.collection.resource_type)}</span>
            <span class="badge {preview.collection.is_complete ? 'badge-ok' : 'badge-warn'}">
              {statusLabel(preview.collection.freshness)}
            </span>
          </div>
          <h3 style="margin: 0; font-size: 16px; font-weight: 600;">{preview.collection.name}</h3>
          <div class="muted" style="margin-top: 2px;">
            {preview.collection.channel_name || preview.collection.owner || '—'}
            {#if preview.collection.sub_playlists.length > 0}
              · {preview.collection.sub_playlists.length} release(s) / playlist(s)
            {:else}
              · {preview.collection.tracks.length} item(s)
            {/if}
          </div>
          <div class="muted mono" style="margin-top: 4px; word-break: break-all;">
            Destination: {preview.destination_preview}
          </div>
        </div>
        <button
          class="btn btn-primary"
          onclick={queueFromPreview}
          disabled={queueing || !!preview.mode_mismatch_message}
        >
          <Icon name="download" size={14} /> Queue Selected
        </button>
      </div>

      {#if preview.mode_mismatch_message}
        <div class="notice notice-warn">
          <Icon name="alert" size={15} />
          <div>
            {preview.mode_mismatch_message}
            <button class="btn btn-sm" style="margin-left: 8px;" onclick={() => setMode('audio')}>
              Switch to Audio Mode
            </button>
          </div>
        </div>
      {/if}

      {#each preview.collection.resolver_notes as note}
        <div class="notice notice-info">{note}</div>
      {/each}

      <!-- Channel Tab Selector -->
      {#if preview.collection.available_tabs.length > 0}
        <div class="row-wrap">
          <span class="field-label" style="margin-right: 4px;">Channel section:</span>
          {#each preview.collection.available_tabs as tab}
            <button
              class="btn btn-sm {preview.collection.selected_tab === tab ? 'btn-primary' : ''}"
              onclick={() => handlePreview(tab)}
              disabled={resolving}
            >
              {statusLabel(tab)}
            </button>
          {/each}
        </div>
      {/if}

      <!-- Video Format Picker (actual yt-dlp formats) -->
      {#if mode === 'video' && videoOnlyFormats.length > 0}
        <div class="field">
          <span class="field-label">Format selection (from yt-dlp)</span>
          <CustomSelect
            value={selectedFormatId}
            ariaLabel="Video format selection"
            searchable={true}
            options={[
              {
                value: '',
                label: `Auto (${settings.video_resolution === 'best' ? 'Best Available' : `up to ${settings.video_resolution}p`} · ${settings.video_container.toUpperCase()})`,
              },
              ...videoOnlyFormats.map((f) => ({
                value: f.format_id,
                label: `[${f.format_id}] ${f.resolution}${f.fps ? ` ${Math.round(f.fps)}fps` : ''} · ${f.ext.toUpperCase()} · ${f.vcodec || ''}${f.requires_merge ? ' + best audio (FFmpeg merge)' : ' (muxed)'}${f.filesize_bytes ? ` · ${formatBytes(f.filesize_bytes)}` : ''}`,
              })),
            ]}
            onChange={(v) => (selectedFormatId = v)}
          />
        </div>
      {/if}

      <!-- Channel Releases / Playlists Selection -->
      {#if preview.collection.sub_playlists.length > 0}
        <div class="row" style="justify-content: space-between;">
          <span class="muted">{selectedPlaylistIds.size} of {preview.collection.sub_playlists.length} selected</span>
          <div class="row">
            <button class="btn btn-ghost btn-sm" onclick={() => selectAllPlaylists(true)}>Select All</button>
            <button class="btn btn-ghost btn-sm" onclick={() => selectAllPlaylists(false)}>None</button>
          </div>
        </div>
        <div class="table-wrap" style="max-height: 260px; overflow-y: auto;">
          <table class="data-table">
            <thead>
              <tr><th></th><th>Release / Playlist</th><th>Tracks</th><th>Music Source</th></tr>
            </thead>
            <tbody>
              {#each preview.collection.sub_playlists as pl}
                <tr onclick={() => togglePlaylist(pl.playlist_id)} onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); togglePlaylist(pl.playlist_id); } }} style="cursor: pointer;">
                  <td><input type="checkbox" aria-label="Select playlist {pl.title}" checked={selectedPlaylistIds.has(pl.playlist_id)} onchange={() => togglePlaylist(pl.playlist_id)} /></td>
                  <td>
                    <div class="row" style="gap: 8px; align-items: center;">
                      {#if pl.artwork_url}
                        <img
                          src={pl.artwork_url}
                          alt={pl.title}
                          style="width: 34px; height: 34px; border-radius: 5px; object-fit: cover; flex-shrink: 0;"
                        />
                      {/if}
                      <span>{pl.title}</span>
                    </div>
                  </td>
                  <td>{pl.track_count ?? '—'}</td>
                  <td class="mono muted">{pl.music_url}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else if preview.collection.tracks.length > 1}
        <div class="row" style="justify-content: space-between;">
          <span class="muted">{selectedTrackIdxs.size} of {preview.collection.tracks.length} selected</span>
          <div class="row">
            <button class="btn btn-ghost btn-sm" onclick={() => selectAllTracks(true)}>Select All</button>
            <button class="btn btn-ghost btn-sm" onclick={() => selectAllTracks(false)}>None</button>
          </div>
        </div>
        <div class="table-wrap" style="max-height: 260px; overflow-y: auto;">
          <table class="data-table">
            <thead>
              <tr><th></th><th>#</th><th>Title</th><th>Artist / Channel</th><th>Duration</th></tr>
            </thead>
            <tbody>
              {#each preview.collection.tracks as t, idx}
                <tr onclick={() => toggleTrack(idx)} onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); toggleTrack(idx); } }} style="cursor: pointer;">
                  <td><input type="checkbox" aria-label="Select track {t.title}" checked={selectedTrackIdxs.has(idx)} onchange={() => toggleTrack(idx)} /></td>
                  <td class="muted">{t.collection_position ?? idx + 1}</td>
                  <td class="cell-truncate">{t.title}</td>
                  <td class="cell-truncate muted">{t.artists.join(', ') || t.primary_artist || t.channel_name || '—'}</td>
                  <td class="muted">{formatDuration(t.duration_seconds)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </section>
  {/if}

  <!-- Recent Activity Summary -->
  <section class="panel" data-tour="mv-recent-downloads">
    <div class="section-head">
      <h2 class="section-title">Recent Downloads</h2>
      <button class="btn btn-ghost btn-sm" onclick={onNavigateDownloads}>View All</button>
    </div>
    {#if recentJobs.length === 0}
      <div class="muted">No downloads yet. Paste a Spotify or YouTube link above to get started.</div>
    {:else}
      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr><th>Item</th><th>Provider</th><th>Mode</th><th>Status</th><th>Progress</th></tr>
          </thead>
          <tbody>
            {#each recentJobs.slice(0, 8) as j}
              {@const st = jobOverallStatus(j)}
              <tr>
                <td class="cell-truncate" title={j.track.title}>
                  <div class="row" style="gap: 8px; min-width: 0;">
                    {#if j.track.artwork_url && !brokenRecentThumbs.has(j.job_id)}
                      <img
                        class="activity-thumb"
                        src={j.track.artwork_url}
                        alt=""
                        loading="lazy"
                        onerror={() => markRecentThumbBroken(j.job_id)}
                      />
                    {/if}
                    <span style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">{j.track.title}</span>
                    {#if j.source_kind === 'direct_source_audio'}
                      <span class="badge badge-accent" style="font-size: 10px; padding: 1px 4px;">Direct</span>
                    {:else if j.source_kind === 'ytm_atv' || j.source_kind === 'spotify_matched_atv'}
                      <span class="badge badge-ok" style="font-size: 10px; padding: 1px 4px;">ATV</span>
                    {:else if j.source_kind === 'ytm_catalogue_song' || j.source_kind === 'spotify_matched_catalogue_song'}
                      <span class="badge badge-info" style="font-size: 10px; padding: 1px 4px;">Song</span>
                    {:else if j.is_fallback_source}
                      <span class="badge badge-warn" style="font-size: 10px; padding: 1px 4px;">Fallback</span>
                    {/if}
                  </div>
                </td>
                <td class="muted">{providerLabel(j.provider)}</td>
                <td><span class="badge">{j.media_mode.toUpperCase()}</span></td>
                <td>
                  <span class="badge {st === 'completed' || st === 'skipped' ? 'badge-ok' : st === 'failed' ? 'badge-err' : st === 'running' ? 'badge-info' : st === 'ready' ? 'badge-accent' : 'badge-warn'}">
                    {statusLabel(st)}
                  </span>
                </td>
                <td style="width: 140px;">
                  <div class="progress"><div class="progress-fill {st === 'completed' ? 'ok' : st === 'failed' ? 'err' : ''}" style="width: {j.progress_percent}%"></div></div>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </section>
</div>
