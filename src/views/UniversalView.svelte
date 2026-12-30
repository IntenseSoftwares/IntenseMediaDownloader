<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import { formatBytes, statusLabel } from '../lib/format';
  import type {
    AppSettings,
    ConflictPolicy,
    ConversionCapability,
    ConversionOptions,
    ConversionPreset,
    LocalFileInspectResult,
    UniversalInspectResult,
    UniversalJob,
    UniversalJobStatus,
  } from '../lib/types';

  interface Props {
    settings: AppSettings;
    jobs: UniversalJob[];
    incomingUrl?: string;
    incomingPaths?: string[];
    onClearIncoming?: () => void;
    onClearIncomingPaths?: () => void;
    onSendToMusicVideo?: (url: string) => void;
    onNavigateDownloads?: () => void;
    onRefresh: () => void;
    onStartTutorial?: () => void;
  }

  let {
    settings,
    jobs,
    incomingUrl = '',
    incomingPaths = [],
    onClearIncoming,
    onClearIncomingPaths,
    onSendToMusicVideo,
    onNavigateDownloads,
    onRefresh,
    onStartTutorial,
  }: Props = $props();

  type Tab = 'download' | 'convert';
  let activeTab = $state<Tab>('download');

  // Shared options state
  function makeDefaultOptions(): ConversionOptions {
    return {
      image_quality: 85,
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
  let presets = $state<ConversionPreset[]>([]);
  let busy = $state(false);
  let errorMsg = $state('');
  let feedback = $state('');

  // Download tab state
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
  let resourceFilter = $state<'all' | 'video' | 'audio' | 'image' | 'document' | 'archive' | 'other'>('all');

  // Convert tab state
  interface StagedLocalFile extends LocalFileInspectResult {
    selected: boolean;
    targetFormat: string;
  }
  let localFiles = $state<StagedLocalFile[]>([]);
  let convDestMode = $state<'source' | 'custom'>('source');
  let convDestDir = $state('');
  let preserveFolderHierarchy = $state(true);
  let batchApplyFormat = $state('');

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
      convDestDir = settings.universal_default_dest || settings.output_dir;
      keepOriginal = settings.universal_keep_original;
      deleteTemp = settings.universal_delete_temp;
      conflictPolicy = settings.conflict_policy;
      initializedDefaults = true;
      api.universalListPresets().then((p) => (presets = p)).catch(() => {});
    }
  });

  $effect(() => {
    if (incomingUrl) {
      activeTab = 'download';
      urlInput = urlInput.trim() ? `${urlInput.trim()}\n${incomingUrl}` : incomingUrl;
      onClearIncoming?.();
    }
  });

  $effect(() => {
    if (incomingPaths && incomingPaths.length > 0) {
      const copy = [...incomingPaths];
      onClearIncomingPaths?.();
      activeTab = 'convert';
      addLocalPaths(copy);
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

  let activeCount = $derived(jobs.filter((j) => isActive(j.status)).length);
  let selectableJobs = $derived(jobs.filter((j) => !isActive(j.status)));
  let allJobsSelected = $derived(selectableJobs.length > 0 && selectableJobs.every((j) => selectedJobIds.has(j.id)));

  let filteredResources = $derived.by(() => {
    if (!inspected) return [];
    if (resourceFilter === 'all') return inspected.resources;
    return inspected.resources.filter((r) => r.category === resourceFilter);
  });

  let selectedResourcesCount = $derived(
    inspected ? inspected.resources.filter((r) => r.selected).length : 0,
  );

  let selectedDlCapability = $derived(
    dlValidOutputs.find((c) => c.output_format === dlTargetFormat) || null,
  );

  let activeConvertCategory = $derived.by(() => {
    if (activeTab === 'download') {
      if (convertMode === 'convert' && selectedDlCapability) {
        return selectedDlCapability.output_category;
      }
      return inspected?.detected?.category || null;
    }
    const sel = localFiles.find((f) => f.selected && f.targetFormat);
    if (!sel) return null;
    const cap = sel.valid_outputs.find((c) => c.output_format === sel.targetFormat);
    return cap?.output_category || sel.detected.category;
  });

  let activeTargetFormat = $derived.by(() => {
    if (activeTab === 'download') return dlTargetFormat;
    const sel = localFiles.find((f) => f.selected && f.targetFormat);
    return sel?.targetFormat || '';
  });

  let commonBatchFormats = $derived.by(() => {
    const selected = localFiles.filter((f) => f.selected && f.valid_outputs.length > 0);
    if (selected.length === 0) return [];
    const seen = new Map<string, string>();
    for (const f of selected) {
      for (const cap of f.valid_outputs) {
        seen.set(cap.output_format, cap.output_display_name);
      }
    }
    return Array.from(seen.entries())
      .filter(([fmt]) => selected.some((f) => f.valid_outputs.some((c) => c.output_format === fmt)))
      .map(([format, label]) => ({ format, label }));
  });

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

  async function pickConvDest() {
    const picked = await open({ directory: true, defaultPath: convDestDir || settings.output_dir });
    if (typeof picked === 'string') {
      convDestDir = picked;
      convDestMode = 'custom';
    }
  }

  async function inspectFirstUrl() {
    const first = urlInput.split(/\r?\n/).map((s) => s.trim()).filter(Boolean)[0];
    if (!first) {
      errorMsg = 'Enter a URL to inspect.';
      return;
    }
    busy = true;
    errorMsg = '';
    feedback = '';
    inspected = null;
    dlValidOutputs = [];
    dlTargetFormat = '';
    try {
      const res = await api.universalInspectUrl(first);
      inspected = res;
      filenameOverride = res.filename || '';
      selectedVariantIdx = 0;
      resourceFilter = 'all';
      if (res.detected && res.kind !== 'webpage' && res.kind !== 'specialized') {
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
        if (inspected.kind === 'webpage') {
          const picked = inspected.resources.filter((r) => r.selected);
          if (picked.length === 0) {
            errorMsg = 'Select at least one discovered resource to download.';
            return;
          }
          for (const r of picked) {
            await api.universalEnqueueDownload({
              url: r.url,
              destination_dir: dest,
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

  async function addLocalPaths(paths: string[]) {
    busy = true;
    errorMsg = '';
    feedback = '';
    const existing = new Set(localFiles.map((f) => f.path));
    const added: StagedLocalFile[] = [];
    const errors: string[] = [];
    for (const p of paths) {
      if (existing.has(p)) continue;
      try {
        const info = await api.universalInspectLocalFile(p);
        added.push({
          ...info,
          selected: info.valid_outputs.length > 0,
          targetFormat: info.valid_outputs[0]?.output_format || '',
        });
        existing.add(p);
      } catch (e) {
        errors.push(`${p}: ${String(e)}`);
      }
    }
    if (added.length > 0) {
      localFiles = [...localFiles, ...added];
      feedback = `Added ${added.length} local file(s) with detected formats.`;
    }
    if (errors.length > 0) {
      errorMsg = errors.slice(0, 3).join(' | ');
    }
    busy = false;
  }

  async function pickLocalFiles() {
    const picked = await open({ multiple: true });
    if (Array.isArray(picked) && picked.length > 0) {
      await addLocalPaths(picked.filter((x): x is string => typeof x === 'string'));
    } else if (typeof picked === 'string') {
      await addLocalPaths([picked]);
    }
  }

  async function pickLocalFolder() {
    const picked = await open({ directory: true });
    if (typeof picked !== 'string') return;
    busy = true;
    errorMsg = '';
    feedback = '';
    try {
      const scanned = await api.universalScanLocalFolder(picked);
      const existing = new Set(localFiles.map((f) => f.path));
      const added: StagedLocalFile[] = [];
      for (const info of scanned) {
        if (existing.has(info.path)) continue;
        added.push({
          ...info,
          selected: info.valid_outputs.length > 0,
          targetFormat: info.valid_outputs[0]?.output_format || '',
        });
      }
      localFiles = [...localFiles, ...added];
      feedback = `Scanned folder: added ${added.length} file(s) (${added.filter((f) => f.valid_outputs.length > 0).length} convertible).`;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }

  function applyPreset(preset: ConversionPreset) {
    opts = { ...opts, ...preset.options };
    let applied = 0;
    if (activeTab === 'download') {
      convertMode = 'convert';
      dlTargetFormat = preset.output_format;
      feedback = `Preset '${preset.label}' ready — inspect or paste a matching URL.`;
      return;
    }
    localFiles = localFiles.map((f) => {
      const matchesIn = preset.input_formats.includes(f.detected.format);
      const canOut = f.valid_outputs.some((o) => o.output_format === preset.output_format);
      if (matchesIn && canOut) {
        applied++;
        return { ...f, selected: true, targetFormat: preset.output_format };
      }
      return f;
    });
    feedback =
      applied > 0
        ? `Applied '${preset.label}' to ${applied} matching file(s).`
        : `No staged files match '${preset.label}' (${preset.input_formats.map((s) => s.toUpperCase()).join('/')} → ${preset.output_format.toUpperCase()}).`;
  }

  function applyBatchFormat() {
    if (!batchApplyFormat) return;
    let count = 0;
    localFiles = localFiles.map((f) => {
      if (f.selected && f.valid_outputs.some((o) => o.output_format === batchApplyFormat)) {
        count++;
        return { ...f, targetFormat: batchApplyFormat };
      }
      return f;
    });
    feedback = `Set output format to ${batchApplyFormat.toUpperCase()} on ${count} compatible file(s).`;
  }

  async function submitLocalConversions() {
    const targets = localFiles.filter((f) => f.selected && f.targetFormat);
    if (targets.length === 0) {
      errorMsg = 'Select at least one convertible file with an output format.';
      return;
    }
    busy = true;
    errorMsg = '';
    feedback = '';
    let queued = 0;
    const errs: string[] = [];
    for (const f of targets) {
      try {
        await api.universalEnqueueLocalConvert({
          input_path: f.path,
          destination_dir: convDestMode === 'custom' ? convDestDir || settings.output_dir : null,
          relative_subpath: preserveFolderHierarchy ? f.relative_subpath : null,
          target_format: f.targetFormat,
          keep_original: true,
          conflict_policy: conflictPolicy,
          conversion_options: opts,
        });
        queued++;
      } catch (e) {
        errs.push(`${f.filename}: ${String(e)}`);
      }
    }
    busy = false;
    if (queued > 0) {
      feedback = `Queued ${queued} local conversion(s).`;
      localFiles = localFiles.filter((f) => !(f.selected && f.targetFormat));
      onRefresh();
    }
    if (errs.length > 0) {
      errorMsg = errs.slice(0, 3).join(' | ');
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
    const removable = jobs.filter((j) => ['completed', 'failed', 'cancelled'].includes(j.status)).length;
    if (removable === 0) return;
    confirmAction = {
      title: 'Clear Universal Job History',
      message: `Clear ${removable} completed, failed, or cancelled record(s)?`,
      confirmLabel: `Clear ${removable}`,
      run: async () => {
        const n = await api.universalClearHistory();
        selectedJobIds = new Set();
        feedback = `Cleared ${n} record(s). Output files on disk were preserved.`;
        onRefresh();
      },
    };
  }
</script>

<div class="page-header" data-tour="uni-header">
  <div>
    <h1 class="page-title">Universal Downloader &amp; Converter</h1>
    <p class="page-subtitle">
      Direct URLs, webpage resources, HLS streams, and local format conversion — {jobs.length} job(s), {activeCount} active
    </p>
  </div>
  <div class="row">
    {#if onStartTutorial}
      <button class="btn btn-ghost btn-sm" onclick={onStartTutorial} title="Open Universal Downloader tutorial">
        <Icon name="help" size={14} /> Tutorial
      </button>
    {/if}
    {#if onNavigateDownloads}
      <button class="btn btn-sm" data-tour="uni-downloads-link" onclick={onNavigateDownloads}>
        <Icon name="download" size={14} /> Manage in Downloads
      </button>
    {/if}
    <div class="segmented" role="tablist" aria-label="Universal workspace mode" data-tour="uni-tabs">
      <button role="tab" aria-selected={activeTab === 'download'} class:active={activeTab === 'download'} onclick={() => (activeTab = 'download')}>
        <Icon name="download" size={14} /> Download
      </button>
      <button role="tab" aria-selected={activeTab === 'convert'} class:active={activeTab === 'convert'} onclick={() => (activeTab = 'convert')}>
        <Icon name="swap" size={14} /> Convert
      </button>
    </div>
    <button class="btn" onclick={askClearHistory}>Clear History</button>
    <button class="btn" onclick={onRefresh}><Icon name="refresh" size={14} /> Refresh</button>
  </div>
</div>

<div class="page-body">
  {#if activeTab === 'download'}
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
              <select class="select" style="width: 170px;" bind:value={dlTargetFormat} aria-label="Output format">
                {#each dlValidOutputs as cap}
                  <option value={cap.output_format}>{cap.output_format.toUpperCase()} — {cap.support_level === 'full' ? 'Full' : 'Best-effort'}</option>
                {/each}
              </select>
            {:else}
              <select class="select" style="width: 170px;" bind:value={dlTargetFormat} aria-label="Output format">
                <option value="">Auto (inspect first)</option>
                <option value="png">PNG (Image)</option>
                <option value="webp">WebP (Image)</option>
                <option value="jpg">JPG (Image)</option>
                <option value="mp4">MP4 (Video)</option>
                <option value="mp3">MP3 (Audio)</option>
                <option value="flac">FLAC (Audio)</option>
                <option value="pdf">PDF (SVG/Doc)</option>
                <option value="html">HTML (Markdown)</option>
                <option value="tar.gz">TAR.GZ (Archive)</option>
              </select>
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
          <button class="btn" onclick={inspectFirstUrl} disabled={busy || !urlInput.trim()}>
            <Icon name="search" size={14} /> Inspect URL
          </button>
          <button class="btn btn-primary" onclick={submitDownload} disabled={busy || !urlInput.trim()}>
            <Icon name="download" size={14} />
            {#if inspected?.kind === 'webpage'}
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
          <button class="btn btn-ghost btn-sm" onclick={() => (inspected = null)}><Icon name="x" size={13} /></button>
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
            <select class="select" bind:value={selectedVariantIdx}>
              {#each inspected.variants as v}
                <option value={v.index}>{v.label}{v.codecs ? ` · ${v.codecs}` : ''}</option>
              {/each}
            </select>
          </div>
        {/if}

        {#if inspected.kind === 'webpage' && inspected.resources.length > 0}
          <div class="row-wrap" style="justify-content: space-between;">
            <div class="row-wrap" style="gap: 4px;">
              {#each ['all', 'video', 'audio', 'image', 'document', 'archive', 'other'] as cat}
                {@const count = cat === 'all' ? inspected.resources.length : inspected.resources.filter((r) => r.category === cat).length}
                {#if cat === 'all' || count > 0}
                  <button
                    class="btn btn-sm {resourceFilter === cat ? 'btn-primary' : ''}"
                    onclick={() => (resourceFilter = cat as typeof resourceFilter)}
                  >
                    {statusLabel(cat)} ({count})
                  </button>
                {/if}
              {/each}
            </div>
            <div class="row">
              <button class="btn btn-sm" onclick={() => { if (inspected) inspected.resources = inspected.resources.map((r) => resourceFilter === 'all' || r.category === resourceFilter ? { ...r, selected: true } : r); }}>Select Shown</button>
              <button class="btn btn-sm" onclick={() => { if (inspected) inspected.resources = inspected.resources.map((r) => resourceFilter === 'all' || r.category === resourceFilter ? { ...r, selected: false } : r); }}>Clear Shown</button>
            </div>
          </div>

          <div class="table-wrap" style="max-height: 280px; overflow-y: auto;">
            <table class="data-table">
              <thead>
                <tr>
                  <th style="width: 32px;"></th>
                  <th>Resource</th>
                  <th>Category</th>
                  <th>Format</th>
                  <th>Source</th>
                </tr>
              </thead>
              <tbody>
                {#each filteredResources as res (res.url)}
                  <tr class:selected={res.selected}>
                    <td>
                      <input
                        class="row-check"
                        type="checkbox"
                        checked={res.selected}
                        onchange={(e) => {
                          if (!inspected) return;
                          const chk = (e.currentTarget as HTMLInputElement).checked;
                          inspected.resources = inspected.resources.map((r) => r.url === res.url ? { ...r, selected: chk } : r);
                        }}
                      />
                    </td>
                    <td class="cell-truncate" title={res.url}>
                      <div style="font-weight: 500;">{res.filename}</div>
                      <div class="muted" style="font-size: 11px;">{res.label}</div>
                    </td>
                    <td><span class="badge"><Icon name={categoryIcon(res.category)} size={12} /> {statusLabel(res.category)}</span></td>
                    <td class="mono">{res.format_hint ? res.format_hint.toUpperCase() : '—'}</td>
                    <td class="muted mono" style="font-size: 11px;">{res.source_tag}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      </section>
    {/if}

  {:else}
    <!-- CONVERT TAB -->
    <section class="panel" style="display: flex; flex-direction: column; gap: 12px;">
      <div class="section-head" style="margin-bottom: 0;">
        <div>
          <h2 class="section-title">Local File &amp; Folder Conversion (100% local, zero uploads)</h2>
          <p class="muted" style="margin: 2px 0 0;">Drag and drop files here or use the buttons below. Real file types are detected by signature, not just extension.</p>
        </div>
        <div class="row">
          <button class="btn" onclick={pickLocalFiles}><Icon name="file" size={14} /> Add Files</button>
          <button class="btn" onclick={pickLocalFolder}><Icon name="folder" size={14} /> Add Folder</button>
        </div>
      </div>

      {#if presets.length > 0}
        <div class="row-wrap" style="gap: 5px;">
          <span class="muted" style="font-size: 11.5px; margin-right: 4px;">Presets:</span>
          {#each presets as p (p.id)}
            <button class="btn btn-sm" title={p.description} onclick={() => applyPreset(p)}>
              {p.label}
            </button>
          {/each}
        </div>
      {/if}

      <div class="grid-3">
        <div class="field" style="grid-column: span 2;">
          <span class="field-label">Output Location</span>
          <div class="row">
            <select class="select" style="width: 170px;" bind:value={convDestMode}>
              <option value="source">Same as source</option>
              <option value="custom">Custom folder</option>
            </select>
            {#if convDestMode === 'custom'}
              <input class="input" value={convDestDir} readonly />
              <button class="btn" onclick={pickConvDest}><Icon name="folder" size={14} /> Browse</button>
            {:else}
              <label class="check-row" style="margin-left: 8px; font-size: 12px;">
                <input type="checkbox" bind:checked={preserveFolderHierarchy} /> Preserve folder structure
              </label>
            {/if}
          </div>
        </div>
        <div class="field">
          <span class="field-label">If Output Exists</span>
          <select class="select" bind:value={conflictPolicy}>
            <option value="rename">Rename (keep both)</option>
            <option value="skip">Skip</option>
            <option value="overwrite">Overwrite</option>
          </select>
        </div>
      </div>

      {#if localFiles.length === 0}
        <div class="empty-state" style="padding: 26px 20px;">
          <h3>Drop local files or click Add Files / Add Folder</h3>
          <p>Supports images (JPG, PNG, WebP, GIF, BMP, TIFF, ICO, SVG), video, audio, Markdown/documents, and archives.</p>
        </div>
      {:else}
        <div class="row-wrap" style="justify-content: space-between;">
          <div class="row">
            {#if commonBatchFormats.length > 0}
              <select class="select" style="width: 190px;" bind:value={batchApplyFormat}>
                <option value="">Set format for selected…</option>
                {#each commonBatchFormats as bf}
                  <option value={bf.format}>{bf.label} ({bf.format.toUpperCase()})</option>
                {/each}
              </select>
              <button class="btn btn-sm" onclick={applyBatchFormat} disabled={!batchApplyFormat}>Apply</button>
            {/if}
            <button class="btn btn-ghost btn-sm" onclick={() => (showAdvanced = !showAdvanced)}>
              <Icon name="settings" size={13} /> {showAdvanced ? 'Hide' : 'Quality'} Options
            </button>
          </div>
          <div class="row">
            <button class="btn btn-sm" onclick={() => (localFiles = [])}>Clear List</button>
            <button class="btn btn-primary" onclick={submitLocalConversions} disabled={busy || !localFiles.some((f) => f.selected && f.targetFormat)}>
              <Icon name="swap" size={14} /> Convert Selected ({localFiles.filter((f) => f.selected && f.targetFormat).length})
            </button>
          </div>
        </div>

        <div class="table-wrap" style="max-height: 290px; overflow-y: auto;">
          <table class="data-table">
            <thead>
              <tr>
                <th style="width: 32px;"></th>
                <th>File</th>
                <th>Detected Type</th>
                <th>Size</th>
                <th>Convert To</th>
                <th>Notes</th>
                <th></th>
              </tr>
            </thead>
            <tbody>
              {#each localFiles as f (f.path)}
                {@const cap = f.valid_outputs.find((o) => o.output_format === f.targetFormat)}
                <tr class:selected={f.selected}>
                  <td>
                    <input
                      class="row-check"
                      type="checkbox"
                      checked={f.selected}
                      disabled={f.valid_outputs.length === 0}
                      onchange={(e) => {
                        const chk = (e.currentTarget as HTMLInputElement).checked;
                        localFiles = localFiles.map((x) => x.path === f.path ? { ...x, selected: chk } : x);
                      }}
                    />
                  </td>
                  <td class="cell-truncate" title={f.path}>
                    <div style="font-weight: 500;">{f.filename}</div>
                    {#if f.relative_subpath}<div class="muted mono" style="font-size: 11px;">{f.relative_subpath}/</div>{/if}
                  </td>
                  <td>
                    <span class="badge {f.detected.extension_mismatch ? 'badge-warn' : ''}" title={f.detected.notes.join(' ')}>
                      <Icon name={categoryIcon(f.detected.category)} size={12} />
                      {f.detected.format.toUpperCase()}
                      {#if f.detected.is_animated} · Anim{/if}
                    </span>
                  </td>
                  <td class="muted" style="white-space: nowrap;">{formatBytes(f.size_bytes)}</td>
                  <td>
                    {#if f.valid_outputs.length > 0}
                      <select
                        class="select"
                        style="width: 150px;"
                        value={f.targetFormat}
                        onchange={(e) => {
                          const val = (e.currentTarget as HTMLSelectElement).value;
                          localFiles = localFiles.map((x) => x.path === f.path ? { ...x, targetFormat: val } : x);
                        }}
                      >
                        {#each f.valid_outputs as out}
                          <option value={out.output_format}>{out.output_format.toUpperCase()}{out.support_level === 'best_effort' ? ' (best-effort)' : ''}</option>
                        {/each}
                      </select>
                    {:else}
                      <span class="muted">No converter available</span>
                    {/if}
                  </td>
                  <td class="muted" style="font-size: 11px; max-width: 240px;">
                    {#if cap?.warning}{cap.warning}{:else if f.detected.extension_mismatch}{f.detected.notes[0]}{:else if f.media_probe?.video_streams?.[0]}{f.media_probe.video_streams[0].codec_name.toUpperCase()} {f.media_probe.video_streams[0].width}×{f.media_probe.video_streams[0].height}{:else}Ready{/if}
                  </td>
                  <td>
                    <button class="btn btn-ghost btn-sm" onclick={() => (localFiles = localFiles.filter((x) => x.path !== f.path))}>
                      <Icon name="x" size={13} />
                    </button>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </section>
  {/if}

  {#if showAdvanced}
    <section class="panel" style="display: flex; flex-direction: column; gap: 10px;">
      <div class="section-head" style="margin-bottom: 0;">
        <h3 class="section-title">Conversion Quality &amp; Output Settings {activeConvertCategory ? `(${statusLabel(activeConvertCategory)})` : ''}</h3>
        <button class="btn btn-ghost btn-sm" onclick={() => (showAdvanced = false)}><Icon name="x" size={13} /></button>
      </div>

      <div class="grid-4">
        {#if activeConvertCategory === 'image' || !activeConvertCategory}
          <div class="field">
            <span class="field-label">Image Quality (1–100)</span>
            <input class="input" type="number" min="1" max="100" bind:value={opts.image_quality} />
          </div>
          <div class="field">
            <span class="field-label">Width (px, optional)</span>
            <input class="input" type="number" min="1" max="8192" bind:value={opts.image_width} placeholder="Auto" />
          </div>
          <div class="field">
            <span class="field-label">Height (px, optional)</span>
            <input class="input" type="number" min="1" max="8192" bind:value={opts.image_height} placeholder="Auto" />
          </div>
          <div class="field">
            <span class="field-label">Background Color</span>
            <input class="input" type="color" bind:value={opts.background_color} style="height: 33px; padding: 2px;" />
          </div>
          <label class="check-row"><input type="checkbox" bind:checked={opts.preserve_transparency} /> Preserve transparency</label>
          <label class="check-row"><input type="checkbox" bind:checked={opts.preserve_aspect_ratio} /> Preserve aspect ratio</label>
        {/if}

        {#if activeConvertCategory === 'video'}
          <label class="check-row" style="grid-column: span 2;">
            <input type="checkbox" bind:checked={opts.remux_if_compatible} /> Remux without re-encoding when compatible
          </label>
          <div class="field">
            <span class="field-label">Video Codec</span>
            <select class="select" bind:value={opts.video_codec}>
              <option value="auto">Auto</option>
              <option value="copy">Copy (stream)</option>
              <option value="h264">H.264 (MP4 compatible)</option>
              <option value="h265">H.265 / HEVC</option>
              <option value="vp9">VP9 (WebM)</option>
              <option value="av1">AV1</option>
            </select>
          </div>
          <div class="field">
            <span class="field-label">Quality / CRF (lower = better)</span>
            <input class="input" type="number" min="0" max="51" bind:value={opts.video_crf} />
          </div>
          <div class="field">
            <span class="field-label">Resolution</span>
            <select class="select" bind:value={opts.video_resolution}>
              <option value="original">Original</option>
              <option value="2160">2160p (4K)</option>
              <option value="1440">1440p</option>
              <option value="1080">1080p</option>
              <option value="720">720p</option>
              <option value="480">480p</option>
            </select>
          </div>
          <div class="field">
            <span class="field-label">Frame Rate (FPS, optional)</span>
            <input class="input" type="number" min="2" max="120" bind:value={opts.video_fps} placeholder="Original" />
          </div>
          <label class="check-row"><input type="checkbox" bind:checked={opts.keep_subtitles} /> Keep subtitles</label>
          <label class="check-row"><input type="checkbox" bind:checked={opts.preserve_chapters} /> Keep chapters</label>
        {/if}

        {#if activeConvertCategory === 'audio' || (activeConvertCategory === 'video' && activeTargetFormat !== 'gif')}
          <div class="field">
            <span class="field-label">Audio Bitrate (kbps)</span>
            <select class="select" bind:value={opts.audio_bitrate_kbps}>
              <option value={96}>96 kbps</option>
              <option value={128}>128 kbps</option>
              <option value={192}>192 kbps</option>
              <option value={256}>256 kbps</option>
              <option value={320}>320 kbps</option>
            </select>
          </div>
          <div class="field">
            <span class="field-label">Sample Rate (Hz)</span>
            <select class="select" bind:value={opts.audio_sample_rate}>
              <option value={null}>Original</option>
              <option value={44100}>44100 Hz</option>
              <option value={48000}>48000 Hz</option>
            </select>
          </div>
          <label class="check-row"><input type="checkbox" bind:checked={opts.preserve_metadata} /> Preserve metadata</label>
        {/if}

        {#if activeConvertCategory === 'document'}
          <label class="check-row"><input type="checkbox" bind:checked={opts.doc_standalone_html} /> Standalone HTML styling</label>
          <label class="check-row"><input type="checkbox" bind:checked={opts.doc_sanitize_html} /> Sanitize embedded HTML/scripts</label>
        {/if}

        {#if activeConvertCategory === 'archive'}
          <div class="field">
            <span class="field-label">Compression Level (0–9)</span>
            <input class="input" type="number" min="0" max="9" bind:value={opts.compression_level} />
          </div>
          <label class="check-row"><input type="checkbox" bind:checked={opts.preserve_dir_structure} /> Preserve directory structure</label>
          <div class="field">
            <span class="field-label">Password (7Z only, optional)</span>
            <input class="input" type="password" bind:value={opts.archive_password} placeholder="Leave blank if none" />
          </div>
        {/if}
      </div>
    </section>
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
    <h3 class="section-title">Universal Queue ({jobs.length})</h3>
    <span class="muted">Downloads &amp; conversions use separate bounded concurrency ({settings.concurrency} downloads · {settings.max_concurrent_conversions} conversions).</span>
  </div>

  {#if jobs.length === 0}
    <div class="empty-state">
      <h3>No universal download or conversion jobs yet</h3>
      <p>Use the Download or Convert tab above to start a single or batch task.</p>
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
          {#each jobs as j (j.id)}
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
                      <button class="btn btn-ghost btn-sm" title="Pause" onclick={() => api.universalPause(j.id)}><Icon name="pause" size={13} /></button>
                    {/if}
                    <button class="btn btn-ghost btn-sm" title="Cancel" onclick={() => api.universalCancel(j.id)}><Icon name="x" size={13} /></button>
                  {:else}
                    {#if ['failed', 'paused', 'cancelled'].includes(j.status)}
                      <button class="btn btn-sm" onclick={() => api.universalRetry(j.id)}>
                        {j.status === 'paused' ? 'Resume' : 'Retry'}
                      </button>
                    {/if}
                    {#if j.output_path}
                      <button class="btn btn-ghost btn-sm" title="Open File Location" onclick={() => api.openFolder(j.output_path || j.destination_dir)}><Icon name="folder" size={13} /></button>
                    {/if}
                    {#if j.error_message || j.warnings.length > 0}
                      <button class="btn btn-ghost btn-sm" title="Details" onclick={() => (expandedJobId = expandedJobId === j.id ? null : j.id)}><Icon name="info" size={13} /></button>
                    {/if}
                    <button class="btn btn-ghost btn-sm" title="Remove record" onclick={() => api.universalRemoveBulk([j.id]).then(onRefresh)}><Icon name="trash" size={13} /></button>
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
