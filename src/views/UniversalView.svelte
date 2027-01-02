<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import ConversionOptionsPanel from '../components/ConversionOptionsPanel.svelte';
  import CustomSelect from '../components/CustomSelect.svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import { formatBytes, formatDuration, statusLabel } from '../lib/format';
  import {
    defaultUniversalFilter,
    filterAndSortUniversalResources,
    inspectUniversalMetadata,
    summarizeUniversalResources,
    type UniversalFilterState,
    type UniversalSortField,
  } from '../lib/universalFilter';
  import BrowserCookieImportModal from '../components/BrowserCookieImportModal.svelte';
  import type {
    AppSettings,
    ConflictPolicy,
    ConversionCapability,
    ConversionOptions,
    FileCategory,
    TransferQueueItem,
    UniversalInspectResult,
    UniversalJob,
    UniversalJobStatus,
  } from '../lib/types';

  interface Props {
    settings: AppSettings;
    jobs: UniversalJob[];
    incomingUrl?: string;
    onClearIncoming?: () => void;
    onSendToMusicVideo?: (url: string) => void;
    onOpenConverter?: () => void;
    onNavigateDownloads?: () => void;
    onRefresh: () => void;
    onStartTutorial?: () => void;
    onSendToDevice?: (items: TransferQueueItem[], sourceLabel: string) => void;
  }

  let {
    settings,
    jobs,
    incomingUrl = '',
    onClearIncoming,
    onSendToMusicVideo,
    onOpenConverter,
    onNavigateDownloads,
    onRefresh,
    onStartTutorial,
    onSendToDevice,
  }: Props = $props();

  // Shared options state
  function makeDefaultOptions(): ConversionOptions {
    return {
      image_quality: 100,
      image_width: null,
      image_height: null,
      preserve_aspect_ratio: true,
      allow_upscale: false,
      background_color: '#ffffff',
      preserve_transparency: true,
      lossless: false,
      preserve_animation: true,
      video_codec: 'auto',
      audio_codec: 'auto',
      video_crf: 21,
      video_bitrate_kbps: null,
      video_resolution: 'original',
      video_fps: null,
      remux_if_compatible: true,
      keep_subtitles: true,
      preserve_chapters: true,
      audio_track_index: null,
      subtitle_track_index: null,
      audio_bitrate_kbps: 192,
      audio_sample_rate: null,
      audio_channels: null,
      preserve_metadata: true,
      pdf_page_size: 'A4',
      doc_standalone_html: true,
      doc_sanitize_html: true,
      compression_level: 6,
      preserve_dir_structure: true,
      archive_password: null,
    };
  }

  let opts = $state<ConversionOptions>(makeDefaultOptions());
  let showAdvanced = $state(false);
  let busy = $state(false);
  let errorMsg = $state('');
  let feedback = $state('');

  // Download state
  let urlInput = $state('');
  let dlDestDir = $state('');
  let filenameOverride = $state('');
  let convertMode = $state<'original' | 'convert'>('original');
  let keepOriginal = $state(false);
  let deleteTemp = $state(true);
  let conflictPolicy = $state<ConflictPolicy>('rename');
  let inspected = $state<UniversalInspectResult | null>(null);
  let dlValidOutputs = $state<ConversionCapability[]>([]);
  let dlTargetFormat = $state('');
  let selectedVariantIdx = $state(0);
  let uFilter = $state<UniversalFilterState>(defaultUniversalFilter());
  let saveSidecar = $state(false);
  let showPixivCookieModal = $state(false);
  let uniSelectAllEl = $state<HTMLInputElement | null>(null);

  // Queue UI state
  let selectedJobIds = $state<Set<string>>(new Set());
  let expandedJobId = $state<string | null>(null);
  let confirmAction = $state<{
    title: string;
    message: string;
    confirmLabel: string;
    run: () => Promise<void>;
  } | null>(null);

  let initializedDefaults = false;
  $effect(() => {
    if (!initializedDefaults) {
      dlDestDir = settings.universal_default_dest || settings.output_dir;
      keepOriginal = settings.universal_keep_original;
      deleteTemp = settings.universal_delete_temp;
      conflictPolicy = settings.conflict_policy === 'overwrite' ? 'rename' : settings.conflict_policy;
      saveSidecar = Boolean(settings.pixiv_save_metadata_sidecar);
      initializedDefaults = true;
    }
  });

  $effect(() => {
    if (incomingUrl) {
      urlInput = urlInput.trim() ? `${urlInput.trim()}\n${incomingUrl}` : incomingUrl;
      onClearIncoming?.();
    }
  });

  const ACTIVE_STATUSES: UniversalJobStatus[] = [
    'pending',
    'inspecting_url',
    'resolving_resource',
    'downloading',
    'download_completed',
    'preparing_conversion',
    'converting',
    'verifying_output',
  ];

  function isActive(st: UniversalJobStatus): boolean {
    return ACTIVE_STATUSES.includes(st);
  }

  let downloadJobs = $derived(jobs.filter((j) => j.kind !== 'local_convert'));
  let activeCount = $derived(downloadJobs.filter((j) => isActive(j.status)).length);
  let selectableJobs = $derived(downloadJobs.filter((j) => !isActive(j.status)));
  let allJobsSelected = $derived(
    selectableJobs.length > 0 && selectableJobs.every((j) => selectedJobIds.has(j.id)),
  );

  let metaAvail = $derived(inspected ? inspectUniversalMetadata(inspected.resources) : null);

  let filteredResources = $derived.by(() => {
    if (!inspected) return [];
    return filterAndSortUniversalResources(inspected.resources, uFilter);
  });

  let resourceSummary = $derived(
    inspected ? summarizeUniversalResources(inspected.resources) : { total: 0, selected: 0, knownBytes: 0, unknownSizeCount: 0 },
  );

  let selectedResourcesCount = $derived(resourceSummary.selected);

  let visibleAllSelected = $derived(
    filteredResources.length > 0 && filteredResources.every((r) => r.selected),
  );
  let visibleSomeSelected = $derived(
    filteredResources.some((r) => r.selected) && !visibleAllSelected,
  );
  $effect(() => {
    if (uniSelectAllEl) {
      uniSelectAllEl.indeterminate = visibleSomeSelected;
    }
  });

  function toggleUniCategory(cat: FileCategory | 'all') {
    if (cat === 'all') {
      uFilter = { ...uFilter, categories: new Set() };
      return;
    }
    const next = new Set(uFilter.categories);
    if (next.has(cat)) next.delete(cat);
    else next.add(cat);
    uFilter = { ...uFilter, categories: next };
  }

  function setVisibleUniSelection(selectedVal: boolean) {
    if (!inspected) return;
    const visUrls = new Set(filteredResources.map((r) => r.url));
    inspected.resources = inspected.resources.map((r) =>
      visUrls.has(r.url) ? { ...r, selected: selectedVal } : r,
    );
  }

  function invertVisibleUniSelection() {
    if (!inspected) return;
    const visUrls = new Set(filteredResources.map((r) => r.url));
    inspected.resources = inspected.resources.map((r) =>
      visUrls.has(r.url) ? { ...r, selected: !r.selected } : r,
    );
  }

  function clearUniFilters() {
    uFilter = defaultUniversalFilter();
  }

  let selectedDlCapability = $derived(
    dlValidOutputs.find((c) => c.output_format === dlTargetFormat) || null,
  );

  let activeConvertCategory = $derived.by(() => {
    if (convertMode === 'convert' && selectedDlCapability) {
      return selectedDlCapability.output_category;
    }
    return inspected?.detected?.category || null;
  });

  let activeTargetFormat = $derived(dlTargetFormat);

  function categoryIcon(cat: string | null | undefined): string {
    switch (cat) {
      case 'image': return 'image';
      case 'video': return 'video';
      case 'audio': return 'audio';
      case 'document': return 'doc';
      case 'archive': return 'archive';
      default: return 'file';
    }
  }

  function statusBadgeClass(st: UniversalJobStatus): string {
    switch (st) {
      case 'completed': return 'badge-ok';
      case 'failed': return 'badge-err';
      case 'cancelled': return 'badge-warn';
      case 'paused': return 'badge-warn';
      case 'converting':
      case 'downloading':
      case 'verifying_output':
        return 'badge-info';
      default:
        return 'badge-accent';
    }
  }

  function humanStatus(st: UniversalJobStatus): string {
    switch (st) {
      case 'inspecting_url': return 'Inspecting URL';
      case 'resolving_resource': return 'Resolving Resource';
      case 'download_completed': return 'Download Completed';
      case 'preparing_conversion': return 'Preparing Conversion';
      case 'verifying_output': return 'Verifying Output';
      default: return statusLabel(st);
    }
  }

  async function pasteUrl() {
    errorMsg = '';
    feedback = '';
    try {
      const txt = (await api.readClipboardText())?.trim() ?? '';
      if (!txt) {
        feedback = 'Clipboard is empty or does not contain plain text.';
        return;
      }
      urlInput = txt;
      feedback = 'Pasted from clipboard. Click Inspect URL or Download.';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function pickDlDest() {
    const picked = await open({ directory: true, defaultPath: dlDestDir || settings.output_dir });
    if (typeof picked === 'string') dlDestDir = picked;
  }

  async function inspectFirstUrl(cursor?: string | null) {
    const first = urlInput.split(/\r?\n/).map((s) => s.trim()).filter(Boolean)[0];
    if (!first) {
      errorMsg = 'Enter a URL to inspect.';
      return;
    }
    busy = true;
    errorMsg = '';
    feedback = '';
    if (!cursor) {
      inspected = null;
      dlValidOutputs = [];
      dlTargetFormat = '';
      uFilter = defaultUniversalFilter();
    }
    try {
      const res = await api.universalInspectUrl(first, cursor ?? null);
      if (cursor && inspected) {
        const seen = new Set(inspected.resources.map((r) => r.dedupe_key || r.url));
        const merged = [...inspected.resources];
        for (const r of res.resources) {
          const dk = r.dedupe_key || r.url;
          if (!seen.has(dk)) {
            seen.add(dk);
            merged.push(r);
          }
        }
        inspected = {
          ...res,
          resources: merged,
          warnings: Array.from(new Set([...inspected.warnings, ...res.warnings])),
        };
      } else {
        inspected = res;
      }
      filenameOverride = res.filename || '';
      selectedVariantIdx = 0;
      if (res.detected && res.kind !== 'webpage' && res.kind !== 'art_gallery' && res.kind !== 'specialized') {
        const outs = await api.universalListValidOutputs(res.detected.format, false);
        dlValidOutputs = outs;
        if (outs.length > 0 && !outs.some((o) => o.output_format === dlTargetFormat)) {
          dlTargetFormat = outs[0].output_format;
        }
      }
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }

  async function submitDownload() {
    const lines = urlInput.split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
    if (lines.length === 0) {
      errorMsg = 'Enter at least one URL.';
      return;
    }
    busy = true;
    errorMsg = '';
    feedback = '';
    let queued = 0;
    try {
      const dest = dlDestDir || settings.output_dir;
      if (lines.length === 1 && inspected && inspected.input_url === lines[0]) {
        if (inspected.kind === 'specialized') {
          onSendToMusicVideo?.(inspected.input_url);
          return;
        }
        if (inspected.kind === 'webpage' || inspected.kind === 'art_gallery') {
          const picked = inspected.resources.filter((r) => r.selected);
          if (picked.length === 0) {
            errorMsg = 'Select at least one discovered resource to download.';
            return;
          }
          for (const r of picked) {
            const targetDest = r.album_or_folder && inspected.kind === 'art_gallery'
              ? `${dest.replace(/[\\/]+$/, '')}/${r.album_or_folder}`
              : dest;
            if (saveSidecar && inspected.kind === 'art_gallery') {
              await api.universalWriteSidecar({
                destinationDir: targetDest,
                filename: r.filename,
                title: r.label,
                creator: inspected.creator ?? null,
                permalink: r.source_permalink || inspected.final_url,
                width: r.width ?? null,
                height: r.height ?? null,
                pageIndex: r.page_index ?? null,
                publishedAt: r.published_at ?? null,
              }).catch(() => {});
            }
            await api.universalEnqueueDownload({
              url: r.url,
              destination_dir: targetDest,
              filename_override: r.filename || null,
              target_format: convertMode === 'convert' && dlTargetFormat ? dlTargetFormat : null,
              convert_after_download: convertMode === 'convert' && Boolean(dlTargetFormat),
              keep_original: keepOriginal,
              delete_temp_on_success: deleteTemp,
              conflict_policy: conflictPolicy,
              conversion_options: opts,
            });
            queued++;
          }
        } else if (inspected.kind === 'encrypted_unsupported') {
          errorMsg = inspected.error || 'Encrypted / DRM-protected stream is unsupported.';
          return;
        } else {
          await api.universalEnqueueDownload({
            url: inspected.input_url,
            destination_dir: dest,
            filename_override: filenameOverride.trim() || null,
            target_format: convertMode === 'convert' && dlTargetFormat ? dlTargetFormat : null,
            convert_after_download: convertMode === 'convert' && Boolean(dlTargetFormat),
            keep_original: keepOriginal,
            delete_temp_on_success: deleteTemp,
            conflict_policy: conflictPolicy,
            variant_index: inspected.variants.length > 0 ? selectedVariantIdx : null,
            conversion_options: opts,
          });
          queued = 1;
        }
        inspected = null;
      } else {
        for (const u of lines) {
          await api.universalEnqueueDownload({
            url: u,
            destination_dir: dest,
            target_format: convertMode === 'convert' && dlTargetFormat ? dlTargetFormat : null,
            convert_after_download: convertMode === 'convert' && Boolean(dlTargetFormat),
            keep_original: keepOriginal,
            delete_temp_on_success: deleteTemp,
            conflict_policy: conflictPolicy,
            conversion_options: opts,
          });
          queued++;
        }
      }
      if (queued > 0) {
        feedback = `Queued ${queued} universal download job(s).`;
        urlInput = '';
        filenameOverride = '';
        onRefresh();
      }
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }

  function toggleOneJob(id: string) {
    const next = new Set(selectedJobIds);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    selectedJobIds = next;
  }

  function toggleAllJobs(checked: boolean) {
    selectedJobIds = checked ? new Set(selectableJobs.map((j) => j.id)) : new Set();
  }

  function askClearHistory() {
    const removable = downloadJobs.filter((j) =>
      ['completed', 'failed', 'cancelled'].includes(j.status),
    );
    if (removable.length === 0) return;
    confirmAction = {
      title: 'Clear Universal Download History',
      message: `Clear ${removable.length} completed, failed, or cancelled download record(s)?`,
      confirmLabel: `Clear ${removable.length}`,
      run: async () => {
        await api.universalRemoveBulk(removable.map((j) => j.id));
        selectedJobIds = new Set();
        feedback = `Cleared ${removable.length} record(s). Output files on disk were preserved.`;
        onRefresh();
      },
    };
  }
</script>

<div class="page-header" data-tour="uni-header">
  <div>
    <h1 class="page-title">Universal Downloader</h1>
    <p class="page-subtitle">
      Direct URLs, webpage resources, HLS streams, and optional download-and-convert — {downloadJobs.length} job(s), {activeCount} active
    </p>
  </div>
  <div class="row">
    {#if onStartTutorial}
      <button class="btn btn-ghost btn-sm" onclick={onStartTutorial} title="Open Universal Downloader tutorial">
        <Icon name="help" size={14} /> Tutorial
      </button>
    {/if}
    {#if onOpenConverter}
      <button class="btn btn-sm" onclick={onOpenConverter} title="Open dedicated local Converter tab">
        <Icon name="swap" size={14} /> Converter
      </button>
    {/if}
    {#if onNavigateDownloads}
      <button class="btn btn-sm" data-tour="uni-downloads-link" onclick={onNavigateDownloads}>
        <Icon name="download" size={14} /> Manage in Downloads
      </button>
    {/if}
    <button class="btn" onclick={askClearHistory}>Clear History</button>
    <button class="btn" onclick={onRefresh}><Icon name="refresh" size={14} /> Refresh</button>
  </div>
</div>

<div class="page-body">
  <section class="panel" data-tour="uni-main-panel" style="display: flex; flex-direction: column; gap: 12px;">
      <div class="section-head" style="margin-bottom: 0;">
        <h2 class="section-title">Universal URL Input (files, webpages, extensionless links, HLS .m3u8)</h2>
        <button class="btn btn-sm" onclick={pasteUrl}><Icon name="paste" size={13} /> Paste</button>
      </div>

      <textarea
        class="textarea"
        data-tour="uni-url-input"
        bind:value={urlInput}
        placeholder={'Paste one or more HTTP/HTTPS URLs (one per line):\nhttps://example.org/photo\nhttps://example.org/video.mkv\nhttps://example.org/downloads-page\nhttps://example.org/media/playlist.m3u8'}
        aria-label="Universal download URLs"
      ></textarea>

      <div class="grid-3" data-tour="uni-dest-row">
        <div class="field" style="grid-column: span 2;">
          <span class="field-label">Destination Folder</span>
          <div class="row">
            <input class="input" value={dlDestDir} readonly />
            <button class="btn" onclick={pickDlDest}><Icon name="folder" size={14} /> Browse</button>
          </div>
        </div>
        <div class="field">
          <span class="field-label">Filename Override (single URL)</span>
          <input class="input" bind:value={filenameOverride} placeholder="Auto-detect from server" />
        </div>
      </div>

      <div class="row-wrap" style="justify-content: space-between; gap: 10px;">
        <div class="row-wrap" style="gap: 10px;" data-tour="uni-mode-row">
          <div class="segmented" role="group" aria-label="Download mode">
            <button class:active={convertMode === 'original'} onclick={() => (convertMode = 'original')}>Download original</button>
            <button class:active={convertMode === 'convert'} onclick={() => (convertMode = 'convert')}>Download &amp; convert</button>
          </div>
          {#if convertMode === 'convert'}
            {#if dlValidOutputs.length > 0}
              <CustomSelect
                value={dlTargetFormat}
                width="185px"
                ariaLabel="Output format"
                options={dlValidOutputs.map((cap) => ({
                  value: cap.output_format,
                  label: `${cap.output_format.toUpperCase()} — ${cap.support_level === 'full' ? 'Full' : 'Best-effort'}`,
                }))}
                onChange={(v) => (dlTargetFormat = v)}
              />
            {:else}
              <CustomSelect
                value={dlTargetFormat}
                width="185px"
                ariaLabel="Output format"
                options={[
                  { value: '', label: 'Auto (inspect first)' },
                  { value: 'png', label: 'PNG (Image)' },
                  { value: 'webp', label: 'WebP (Image)' },
                  { value: 'jpg', label: 'JPG (Image)' },
                  { value: 'mp4', label: 'MP4 (Video)' },
                  { value: 'mp3', label: 'MP3 (Audio)' },
                  { value: 'flac', label: 'FLAC (Audio)' },
                  { value: 'pdf', label: 'PDF (SVG/Doc)' },
                  { value: 'html', label: 'HTML (Markdown)' },
                  { value: 'tar.gz', label: 'TAR.GZ (Archive)' },
                ]}
                onChange={(v) => (dlTargetFormat = v)}
              />
            {/if}
            <label class="check-row" style="font-size: 12px;">
              <input type="checkbox" bind:checked={keepOriginal} /> Keep original
            </label>
          {/if}
          <button class="btn btn-ghost btn-sm" onclick={() => (showAdvanced = !showAdvanced)}>
            <Icon name="settings" size={13} /> {showAdvanced ? 'Hide' : 'Quality'} Options
          </button>
        </div>

        <div class="row" data-tour="uni-action-btns">
          {#if onSendToDevice}
            <button
              class="btn"
              disabled={!urlInput.trim()}
              onclick={() => {
                const u = urlInput.trim();
                const items: TransferQueueItem[] = /^https?:\/\//i.test(u)
                  ? [{ item_id: 'uni_0', url: u, mode: 'auto', output_format: dlTargetFormat || 'original', client_category_hint: 'universal' }]
                  : [];
                onSendToDevice?.(items, 'Universal Downloader');
              }}
            >
              <Icon name="devices" size={14} /> Send to Device
            </button>
          {/if}
          <button class="btn" onclick={() => inspectFirstUrl(null)} disabled={busy || !urlInput.trim()}>
            <Icon name="search" size={14} /> Inspect URL
          </button>
          {#if busy}
            <button type="button" class="btn btn-danger btn-sm" onclick={() => api.universalCancelDiscovery()}>
              Cancel
            </button>
          {/if}
          <button class="btn btn-primary" onclick={submitDownload} disabled={busy || !urlInput.trim()}>
            <Icon name="download" size={14} />
            {#if inspected?.kind === 'webpage' || inspected?.kind === 'art_gallery'}
              Download Selected ({selectedResourcesCount})
            {:else if inspected?.kind === 'specialized'}
              Open in Music &amp; Video
            {:else if convertMode === 'convert'}
              Download &amp; Convert
            {:else}
              Download
            {/if}
          </button>
        </div>
      </div>

      {#if selectedDlCapability?.warning && convertMode === 'convert'}
        <div class="notice notice-warn">{selectedDlCapability.warning}</div>
      {/if}
    </section>

    {#if inspected}
      <section class="panel" style="display: flex; flex-direction: column; gap: 10px;">
        <div class="section-head" style="margin-bottom: 0;">
          <div class="row-wrap">
            <span class="badge badge-accent">
              {#if inspected.kind === 'specialized'}Specialized Pipeline
              {:else if inspected.kind === 'webpage'}Webpage ({inspected.resources.length} found)
              {:else if inspected.kind === 'generic_media'}{inspected.extractor_name || 'Media Extractor'}
              {:else if inspected.kind === 'hls_master' || inspected.kind === 'hls_media'}HLS Stream
              {:else}Direct File{/if}
            </span>
            <strong>{inspected.title || inspected.filename}</strong>
            {#if inspected.detected}
              <span class="badge">
                <Icon name={categoryIcon(inspected.detected.category)} size={12} />
                {inspected.detected.format.toUpperCase()} ({inspected.detected.detected_by})
              </span>
            {/if}
            {#if inspected.content_length}<span class="badge">{formatBytes(inspected.content_length)}</span>{/if}
            {#if inspected.accepts_ranges}<span class="badge badge-ok">Resumable</span>{/if}
            {#if inspected.is_live}<span class="badge badge-warn">LIVE</span>{/if}
          </div>
          <button type="button" class="btn btn-ghost btn-sm" aria-label="Close URL inspection" onclick={() => (inspected = null)}><Icon name="x" size={13} /></button>
        </div>

        {#if inspected.kind === 'specialized'}
          <div class="notice notice-info" style="justify-content: space-between; align-items: center;">
            <span>{inspected.extractor_formats_note}</span>
            <button class="btn btn-primary btn-sm" onclick={() => onSendToMusicVideo?.(inspected!.input_url)}>
              Open in Music &amp; Video
            </button>
          </div>
        {/if}

        {#if inspected.extractor_formats_note && inspected.kind === 'generic_media'}
          <div class="notice notice-info">{inspected.extractor_formats_note}</div>
        {/if}
        {#if inspected.error}
          <div class="notice notice-err">{inspected.error}</div>
        {/if}
        {#each inspected.warnings as w}
          <div class="notice notice-warn">{w}</div>
        {/each}

        {#if inspected.variants.length > 0}
          <div class="field">
            <span class="field-label">HLS Variant / Quality</span>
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

        {#if (inspected.kind === 'webpage' || inspected.kind === 'art_gallery') && inspected.resources.length > 0 && metaAvail}
          {#if inspected.kind === 'art_gallery'}
            <div class="row-wrap" style="justify-content: space-between; gap: 8px; padding: 8px 10px; border-radius: var(--radius-md); background: var(--bg-subtle); border: 1px solid var(--border);">
              <div class="row-wrap" style="gap: 8px;">
                <span class="badge {inspected.used_auth_session ? 'badge-ok' : 'badge-info'}">
                  {inspected.used_auth_session ? 'Authorized session' : 'Anonymous / public'}
                </span>
                {#if inspected.auth_status === 'auth_required' || inspected.auth_status === 'auth_expired'}
                  <span class="badge badge-warn">{inspected.auth_status === 'auth_expired' ? 'Session expired' : 'Sign-in needed for restricted works'}</span>
                {/if}
                <label class="check-row" style="font-size: 12px;">
                  <input type="checkbox" bind:checked={saveSidecar} /> Save metadata JSON sidecar
                </label>
              </div>
              <div class="row" style="gap: 6px;">
                <button type="button" class="btn btn-sm" onclick={() => (showPixivCookieModal = true)}>
                  <Icon name="lock" size={12} /> Connect Pixiv Session
                </button>
                <button type="button" class="btn btn-sm" onclick={() => inspectFirstUrl(null)}>
                  <Icon name="refresh" size={12} /> Verify / Refresh
                </button>
              </div>
            </div>
          {/if}

          <div class="row-wrap" style="justify-content: space-between; gap: 8px;">
            <div class="row-wrap" style="gap: 6px;" role="group" aria-label="Filter discovered files by category">
              <button
                type="button"
                class="filter-chip"
                class:active={uFilter.categories.size === 0}
                aria-pressed={uFilter.categories.size === 0}
                onclick={() => toggleUniCategory('all')}
              >
                All ({inspected.resources.length})
              </button>
              {#each metaAvail.categories as c (c.category)}
                {@const act = uFilter.categories.has(c.category)}
                <button
                  type="button"
                  class="filter-chip"
                  class:active={act}
                  aria-pressed={act}
                  onclick={() => toggleUniCategory(c.category)}
                >
                  {statusLabel(c.category)} ({c.count})
                </button>
              {/each}
            </div>
            <div class="row-wrap" style="gap: 6px;">
              <span class="badge badge-accent">
                Total {resourceSummary.total} · Visible {filteredResources.length} · Selected {resourceSummary.selected}
              </span>
              {#if resourceSummary.knownBytes > 0}
                <span class="badge">{formatBytes(resourceSummary.knownBytes)} known</span>
              {/if}
              {#if resourceSummary.unknownSizeCount > 0}
                <span class="badge">{resourceSummary.unknownSizeCount} unknown size</span>
              {/if}
              {#if (inspected.skipped_count ?? 0) > 0}
                <span class="badge badge-warn">{inspected.skipped_count} skipped</span>
              {/if}
            </div>
          </div>

          <div class="row-wrap" style="gap: 8px;">
            <input
              class="input"
              style="flex: 1; min-width: 170px;"
              type="search"
              placeholder="Search filename or URL…"
              aria-label="Search discovered resources"
              value={uFilter.keyword}
              oninput={(e) => (uFilter = { ...uFilter, keyword: (e.currentTarget as HTMLInputElement).value })}
            />
            <input
              class="input"
              style="width: 120px;"
              placeholder="Include…"
              aria-label="Include pattern"
              value={uFilter.includePattern}
              oninput={(e) => (uFilter = { ...uFilter, includePattern: (e.currentTarget as HTMLInputElement).value })}
            />
            <input
              class="input"
              style="width: 120px;"
              placeholder="Exclude…"
              aria-label="Exclude pattern"
              value={uFilter.excludePattern}
              oninput={(e) => (uFilter = { ...uFilter, excludePattern: (e.currentTarget as HTMLInputElement).value })}
            />
            {#if metaAvail.extensions.length > 1}
              <CustomSelect
                value={uFilter.extension}
                width="115px"
                compact={true}
                ariaLabel="Filter by extension"
                options={[
                  { value: '', label: 'All ext' },
                  ...metaAvail.extensions.map((ext) => ({ value: ext, label: `.${ext.toUpperCase()}` })),
                ]}
                onChange={(v) => (uFilter = { ...uFilter, extension: v })}
              />
            {/if}
            {#if metaAvail.albums.length > 1}
              <CustomSelect
                value={uFilter.album}
                width="140px"
                compact={true}
                ariaLabel="Filter by album or folder"
                options={[
                  { value: '', label: 'All albums' },
                  ...metaAvail.albums.map((a) => ({ value: a, label: a })),
                ]}
                onChange={(v) => (uFilter = { ...uFilter, album: v })}
              />
            {/if}
            {#if metaAvail.hasSize}
              <input class="input" type="number" min="0" step="0.5" style="width: 82px;" placeholder="Min MB" aria-label="Minimum size in MB" value={uFilter.minSizeMb} oninput={(e) => (uFilter = { ...uFilter, minSizeMb: (e.currentTarget as HTMLInputElement).value })} />
              <input class="input" type="number" min="0" step="0.5" style="width: 82px;" placeholder="Max MB" aria-label="Maximum size in MB" value={uFilter.maxSizeMb} oninput={(e) => (uFilter = { ...uFilter, maxSizeMb: (e.currentTarget as HTMLInputElement).value })} />
            {/if}
            {#if metaAvail.hasDimensions}
              <input class="input" type="number" min="0" step="100" style="width: 88px;" placeholder="Min W px" aria-label="Minimum width pixels" value={uFilter.minWidth} oninput={(e) => (uFilter = { ...uFilter, minWidth: (e.currentTarget as HTMLInputElement).value })} />
            {/if}
            {#if metaAvail.hasDuration}
              <input class="input" type="number" min="0" step="10" style="width: 88px;" placeholder="Min sec" aria-label="Minimum duration seconds" value={uFilter.minDurationSec} oninput={(e) => (uFilter = { ...uFilter, minDurationSec: (e.currentTarget as HTMLInputElement).value })} />
            {/if}
            <CustomSelect
              value={uFilter.sortBy}
              width="125px"
              compact={true}
              ariaLabel="Sort results"
              options={[
                { value: 'order', label: 'Sort: Order' },
                { value: 'name', label: 'Sort: Name' },
                { value: 'size', label: 'Sort: Size' },
                { value: 'type', label: 'Sort: Type' },
                ...(metaAvail.hasDate ? [{ value: 'date', label: 'Sort: Date' }] : []),
                ...(metaAvail.hasDuration ? [{ value: 'duration', label: 'Sort: Duration' }] : []),
                ...(metaAvail.hasDimensions ? [{ value: 'dimensions', label: 'Sort: Dimensions' }] : []),
              ]}
              onChange={(v) => (uFilter = { ...uFilter, sortBy: v as UniversalSortField })}
            />
            <button
              type="button"
              class="btn btn-sm"
              aria-label="Toggle sort direction"
              onclick={() => (uFilter = { ...uFilter, sortDir: uFilter.sortDir === 'asc' ? 'desc' : 'asc' })}
            >
              {uFilter.sortDir === 'asc' ? '↑ Asc' : '↓ Desc'}
            </button>
            <button type="button" class="btn btn-ghost btn-sm" onclick={clearUniFilters}>Clear Filters</button>
          </div>

          <div class="row-wrap" style="justify-content: space-between; gap: 8px;">
            <div class="row-wrap" style="gap: 6px;">
              <label class="check-row" style="font-weight: 500;">
                <input
                  type="checkbox"
                  bind:this={uniSelectAllEl}
                  checked={visibleAllSelected}
                  onchange={(e) => setVisibleUniSelection((e.currentTarget as HTMLInputElement).checked)}
                  aria-label="Select or deselect all visible resources"
                />
                Select Visible ({filteredResources.length})
              </label>
              <button type="button" class="btn btn-sm" onclick={() => { if (inspected) inspected.resources = inspected.resources.map((r) => ({ ...r, selected: true })); }}>Select All</button>
              <button type="button" class="btn btn-sm" onclick={() => { if (inspected) inspected.resources = inspected.resources.map((r) => ({ ...r, selected: false })); }}>Deselect All</button>
              <button type="button" class="btn btn-sm" onclick={invertVisibleUniSelection}>Invert Visible</button>
              {#if inspected.next_cursor && !inspected.exhausted}
                <button type="button" class="btn btn-primary btn-sm" disabled={busy} onclick={() => inspectFirstUrl(inspected!.next_cursor)}>
                  Continue Pagination
                </button>
              {/if}
            </div>
            <div class="row" style="gap: 6px;">
              <span class="muted" style="font-size: 11.5px;">Conflicts:</span>
              <CustomSelect
                value={conflictPolicy}
                width="145px"
                compact={true}
                ariaLabel="Filename conflict policy"
                options={[
                  { value: 'rename', label: 'Keep both (rename)' },
                  { value: 'skip', label: 'Skip existing' },
                  { value: 'overwrite', label: 'Overwrite' },
                ]}
                onChange={(v) => (conflictPolicy = v as ConflictPolicy)}
              />
            </div>
          </div>

          <div class="table-wrap" style="max-height: 320px; overflow-y: auto;">
            <table class="data-table">
              <thead>
                <tr>
                  <th style="width: 40px;"></th>
                  <th>Resource</th>
                  <th>Category</th>
                  <th>Format / Info</th>
                  <th>Source</th>
                </tr>
              </thead>
              <tbody>
                {#each filteredResources as res (res.url)}
                  <tr
                    class="table-row-clickable"
                    class:selected={res.selected}
                    onclick={(e) => {
                      if ((e.target as HTMLElement | null)?.closest('input, button, a')) return;
                      if (!inspected) return;
                      inspected.resources = inspected.resources.map((r) => r.url === res.url ? { ...r, selected: !r.selected } : r);
                    }}
                  >
                    <td>
                      <input
                        class="row-check"
                        type="checkbox"
                        checked={res.selected}
                        aria-label={`Select ${res.filename}`}
                        onchange={(e) => {
                          if (!inspected) return;
                          const chk = (e.currentTarget as HTMLInputElement).checked;
                          inspected.resources = inspected.resources.map((r) => r.url === res.url ? { ...r, selected: chk } : r);
                        }}
                      />
                    </td>
                    <td class="cell-truncate" title={res.url}>
                      <div style="font-weight: 500;">{res.filename}</div>
                      <div class="muted" style="font-size: 11px;">
                        {res.label}
                        {#if res.published_at} · {res.published_at.slice(0, 10)}{/if}
                      </div>
                    </td>
                    <td><span class="badge"><Icon name={categoryIcon(res.category)} size={12} /> {statusLabel(res.category)}</span></td>
                    <td class="mono" style="font-size: 11.5px; white-space: nowrap;">
                      {res.format_hint ? res.format_hint.toUpperCase() : '—'}
                      {#if res.width && res.height} · {res.width}×{res.height}{/if}
                      {#if res.size_bytes} · {formatBytes(res.size_bytes)}{/if}
                      {#if res.duration_seconds} · {formatDuration(res.duration_seconds)}{/if}
                    </td>
                    <td class="muted mono" style="font-size: 11px;">{res.source_tag}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      </section>
    {/if}

  {#if showAdvanced}
    <ConversionOptionsPanel
      bind:opts
      activeCategory={activeConvertCategory}
      activeTargetFormat={activeTargetFormat}
      onClose={() => (showAdvanced = false)}
    />
  {/if}

  {#if errorMsg}<div class="notice notice-err">{errorMsg}</div>{/if}
  {#if feedback}<div class="notice notice-ok">{feedback}</div>{/if}

  {#if selectedJobIds.size > 0}
    <div class="bulk-bar">
      <span style="font-weight: 500;">{selectedJobIds.size} selected</span>
      <div class="row">
        <button class="btn btn-sm" onclick={() => (selectedJobIds = new Set())}>Clear Selection</button>
        <button
          class="btn btn-danger btn-sm"
          onclick={async () => {
            await api.universalRemoveBulk(Array.from(selectedJobIds));
            selectedJobIds = new Set();
            onRefresh();
          }}
        >
          Remove Selected ({selectedJobIds.size})
        </button>
      </div>
    </div>
  {/if}

  <div class="section-head" style="margin-bottom: -4px;" data-tour="uni-queue-section">
    <h3 class="section-title">Universal Download Queue ({downloadJobs.length})</h3>
    <span class="muted">Downloads &amp; conversions use separate bounded concurrency ({settings.concurrency} downloads · {settings.max_concurrent_conversions} conversions).</span>
  </div>

  {#if downloadJobs.length === 0}
    <div class="empty-state">
      <h3>No universal download jobs yet</h3>
      <p>Paste a URL above to inspect and download files, webpages, or HLS streams.</p>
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
                checked={allJobsSelected}
                disabled={selectableJobs.length === 0}
                onchange={(e) => toggleAllJobs((e.currentTarget as HTMLInputElement).checked)}
                aria-label="Select all universal jobs"
              />
            </th>
            <th>File</th>
            <th>Formats</th>
            <th>Size</th>
            <th>Download</th>
            <th>Conversion</th>
            <th>Status</th>
            <th>Actions</th>
          </tr>
        </thead>
        <tbody>
          {#each downloadJobs as j (j.id)}
            <tr class:selected={selectedJobIds.has(j.id)}>
              <td>
                <input
                  class="row-check"
                  type="checkbox"
                  checked={selectedJobIds.has(j.id)}
                  disabled={isActive(j.status)}
                  onchange={() => toggleOneJob(j.id)}
                />
              </td>
              <td class="cell-truncate" title={j.source}>
                <div style="font-weight: 500;">{j.filename}</div>
                <div class="muted" style="font-size: 11px;">
                  {j.kind === 'local_convert' ? 'Local' : j.kind === 'hls' ? 'HLS' : j.kind === 'generic_media' ? 'yt-dlp' : 'URL'}
                  {#if j.mode_note} · {j.mode_note}{/if}
                </div>
              </td>
              <td style="white-space: nowrap;">
                <span class="badge mono">
                  {j.detected_format ? j.detected_format.toUpperCase() : '?'}
                  {#if j.target_format} → {j.target_format.toUpperCase()}{/if}
                </span>
              </td>
              <td class="muted" style="white-space: nowrap;">
                {formatBytes(j.downloaded_bytes)}{#if j.total_bytes && j.kind !== 'local_convert'} / {formatBytes(j.total_bytes)}{/if}
              </td>
              <td style="width: 110px;">
                {#if j.kind === 'local_convert'}
                  <span class="muted">—</span>
                {:else}
                  <div class="progress">
                    <div
                      class="progress-fill {j.status === 'downloading' ? 'active-sheen' : j.download_progress >= 100 ? 'ok' : j.status === 'failed' ? 'err' : ''}"
                      style="width: {j.download_progress}%"
                    ></div>
                  </div>
                  <div class="muted" style="font-size: 10.5px;">{Math.round(j.download_progress)}%{j.speed_text && j.status === 'downloading' ? ` · ${j.speed_text}` : ''}</div>
                {/if}
              </td>
              <td style="width: 115px;">
                {#if !j.target_format}
                  <span class="muted">—</span>
                {:else if j.status === 'converting' && j.conversion_progress == null}
                  <div class="progress"><div class="progress-fill active-sheen" style="width: 100%"></div></div>
                  <div class="muted" style="font-size: 10.5px;">Converting…</div>
                {:else if j.conversion_progress != null}
                  <div class="progress">
                    <div
                      class="progress-fill {j.status === 'converting' ? 'active-sheen' : j.status === 'completed' ? 'ok' : j.status === 'failed' ? 'err' : ''}"
                      style="width: {j.conversion_progress}%"
                    ></div>
                  </div>
                  <div class="muted" style="font-size: 10.5px;">{Math.round(j.conversion_progress)}%</div>
                {:else}
                  <span class="muted" style="font-size: 11px;">{j.status === 'preparing_conversion' ? 'Queued' : '—'}</span>
                {/if}
              </td>
              <td>
                <span class="badge {statusBadgeClass(j.status)}" title={j.error_message || j.warnings.join(' | ')}>
                  {humanStatus(j.status)}
                </span>
              </td>
              <td>
                <div class="row" style="gap: 3px;">
                  {#if isActive(j.status)}
                    {#if j.status === 'downloading' && j.kind === 'direct_url' && j.accepts_ranges}
                      <button type="button" class="btn btn-ghost btn-sm" title="Pause" aria-label="Pause download" onclick={() => api.universalPause(j.id)}><Icon name="pause" size={13} /></button>
                    {/if}
                    <button type="button" class="btn btn-ghost btn-sm" title="Cancel" aria-label="Cancel download" onclick={() => api.universalCancel(j.id)}><Icon name="x" size={13} /></button>
                  {:else}
                    {#if ['failed', 'paused', 'cancelled'].includes(j.status)}
                      <button class="btn btn-sm" onclick={() => api.universalRetry(j.id)}>
                        {j.status === 'paused' ? 'Resume' : 'Retry'}
                      </button>
                    {/if}
                    {#if j.output_path}
                      <button type="button" class="btn btn-ghost btn-sm" title="Open File Location" aria-label="Open file location" onclick={() => api.openFolder(j.output_path || j.destination_dir)}><Icon name="folder" size={13} /></button>
                    {/if}
                    {#if j.error_message || j.warnings.length > 0}
                      <button type="button" class="btn btn-ghost btn-sm" title="Details" aria-label="Toggle download details" onclick={() => (expandedJobId = expandedJobId === j.id ? null : j.id)}><Icon name="info" size={13} /></button>
                    {/if}
                    <button type="button" class="btn btn-ghost btn-sm" title="Remove record" aria-label="Remove download record" onclick={() => api.universalRemoveBulk([j.id]).then(onRefresh)}><Icon name="trash" size={13} /></button>
                  {/if}
                </div>
              </td>
            </tr>
            {#if expandedJobId === j.id}
              <tr>
                <td colspan="8" style="background: var(--bg-subtle); font-size: 11.5px;">
                  {#if j.error_message}
                    <div style="color: var(--err); margin-bottom: 4px;"><strong>Error:</strong> {j.error_message}</div>
                  {/if}
                  {#if j.warnings.length > 0}
                    <div style="color: var(--warn);"><strong>Notes:</strong> {j.warnings.join(' · ')}</div>
                  {/if}
                  {#if j.tool_used}
                    <div class="muted" style="margin-top: 2px;">Engine: <span class="mono">{j.tool_used}</span> · Destination: <span class="mono">{j.output_path || j.destination_dir}</span></div>
                  {/if}
                </td>
              </tr>
            {/if}
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</div>

{#if showPixivCookieModal}
  <BrowserCookieImportModal
    initialScopes={['pixiv']}
    onImported={() => {
      showPixivCookieModal = false;
      feedback = 'Imported encrypted Pixiv session cookies. Click Verify / Refresh to inspect authorized works.';
    }}
    onFallbackToNetscape={async () => {
      showPixivCookieModal = false;
      try {
        const picked = await open({
          title: 'Select Netscape cookies.txt for Pixiv',
          filters: [{ name: 'Cookies file', extensions: ['txt'] }],
        });
        if (typeof picked === 'string' && picked.trim()) {
          await api.importSocialCookieFile(picked, 'Pixiv cookies.txt', ['pixiv']);
          feedback = 'Imported encrypted Pixiv cookies.txt session. Click Verify / Refresh to inspect authorized works.';
        }
      } catch (e) {
        feedback = `Pixiv cookie import failed: ${e}`;
      }
    }}
    onClose={() => (showPixivCookieModal = false)}
  />
{/if}

{#if confirmAction}
  <ConfirmDialog
    title={confirmAction.title}
    message={confirmAction.message}
    detail="Only queue history records are removed. Saved or converted files on disk are kept untouched."
    confirmLabel={confirmAction.confirmLabel}
    danger={true}
    onConfirm={async () => {
      const a = confirmAction;
      confirmAction = null;
      if (a) await a.run();
    }}
    onCancel={() => (confirmAction = null)}
  />
{/if}
