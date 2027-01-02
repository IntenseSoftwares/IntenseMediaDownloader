<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import ConversionOptionsPanel from '../components/ConversionOptionsPanel.svelte';
  import CustomSelect from '../components/CustomSelect.svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import { formatBytes, statusLabel } from '../lib/format';
  import type {
    AppSettings,
    ConflictPolicy,
    ConversionOptions,
    ConversionPreset,
    LocalFileInspectResult,
    UniversalJob,
    UniversalJobStatus,
  } from '../lib/types';

  interface Props {
    settings: AppSettings;
    jobs: UniversalJob[];
    incomingPaths?: string[];
    onClearIncomingPaths?: () => void;
    onNavigateDownloads?: () => void;
    onRefresh: () => void;
    onStartTutorial?: () => void;
  }

  let {
    settings,
    jobs,
    incomingPaths = [],
    onClearIncomingPaths,
    onNavigateDownloads,
    onRefresh,
    onStartTutorial,
  }: Props = $props();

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

  interface StagedLocalFile extends LocalFileInspectResult {
    selected: boolean;
    targetFormat: string;
  }

  let opts = $state<ConversionOptions>(makeDefaultOptions());
  let showAdvanced = $state(false);
  let presets = $state<ConversionPreset[]>([]);
  let busy = $state(false);
  let errorMsg = $state('');
  let feedback = $state('');

  let localFiles = $state<StagedLocalFile[]>([]);
  let convDestMode = $state<'source' | 'custom'>('source');
  let convDestDir = $state('');
  let conflictPolicy = $state<ConflictPolicy>('rename');
  let preserveFolderHierarchy = $state(true);
  let batchApplyFormat = $state('');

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
      convDestDir = settings.universal_default_dest || settings.output_dir;
      conflictPolicy = settings.conflict_policy;
      initializedDefaults = true;
      api.universalListPresets().then((p) => (presets = p)).catch(() => {});
    }
  });

  $effect(() => {
    if (incomingPaths && incomingPaths.length > 0) {
      const copy = [...incomingPaths];
      onClearIncomingPaths?.();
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

  let convertJobs = $derived(jobs.filter((j) => j.kind === 'local_convert'));
  let activeCount = $derived(convertJobs.filter((j) => isActive(j.status)).length);
  let selectableJobs = $derived(convertJobs.filter((j) => !isActive(j.status)));
  let allJobsSelected = $derived(
    selectableJobs.length > 0 && selectableJobs.every((j) => selectedJobIds.has(j.id)),
  );

  let activeConvertCategory = $derived.by(() => {
    const sel = localFiles.find((f) => f.selected && f.targetFormat);
    if (!sel) return null;
    const cap = sel.valid_outputs.find((c) => c.output_format === sel.targetFormat);
    return cap?.output_category || sel.detected.category;
  });

  let activeTargetFormat = $derived.by(() => {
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
      case 'cancelled':
      case 'paused': return 'badge-warn';
      case 'converting':
      case 'verifying_output': return 'badge-info';
      default: return 'badge-accent';
    }
  }

  function humanStatus(st: UniversalJobStatus): string {
    switch (st) {
      case 'preparing_conversion': return 'Preparing Conversion';
      case 'verifying_output': return 'Verifying Output';
      default: return statusLabel(st);
    }
  }

  async function pickConvDest() {
    const picked = await open({ directory: true, defaultPath: convDestDir || settings.output_dir });
    if (typeof picked === 'string') {
      convDestDir = picked;
      convDestMode = 'custom';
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
    const removable = convertJobs.filter((j) =>
      ['completed', 'failed', 'cancelled'].includes(j.status),
    );
    if (removable.length === 0) return;
    confirmAction = {
      title: 'Clear Converter History',
      message: `Clear ${removable.length} completed, failed, or cancelled conversion record(s)?`,
      confirmLabel: `Clear ${removable.length}`,
      run: async () => {
        await api.universalRemoveBulk(removable.map((j) => j.id));
        selectedJobIds = new Set();
        feedback = `Cleared ${removable.length} conversion record(s). Output files on disk were preserved.`;
        onRefresh();
      },
    };
  }
</script>

<div class="page-header" data-tour="conv-header">
  <div>
    <h1 class="page-title">Converter</h1>
    <p class="page-subtitle">
      Local file &amp; folder conversion (100% local, zero uploads) — {convertJobs.length} job(s), {activeCount} active
    </p>
  </div>
  <div class="row">
    {#if onStartTutorial}
      <button class="btn btn-ghost btn-sm" onclick={onStartTutorial} title="Open Converter tutorial">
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
  <section class="panel" data-tour="conv-main-panel" style="display: flex; flex-direction: column; gap: 12px;">
    <div class="section-head" style="margin-bottom: 0;">
      <div>
        <h2 class="section-title">Stage Local Files &amp; Folders</h2>
        <p class="muted" style="margin: 2px 0 0;">
          Drag and drop files here or use the buttons below. Real file types are detected by signature, not just extension.
        </p>
      </div>
      <div class="row" data-tour="conv-add-btns">
        <button class="btn" onclick={pickLocalFiles}><Icon name="file" size={14} /> Add Files</button>
        <button class="btn" onclick={pickLocalFolder}><Icon name="folder" size={14} /> Add Folder</button>
      </div>
    </div>

    {#if presets.length > 0}
      <div class="row-wrap" style="gap: 5px;" data-tour="conv-presets">
        <span class="muted" style="font-size: 11.5px; margin-right: 4px;">Presets:</span>
        {#each presets as p (p.id)}
          <button class="btn btn-sm" title={p.description} onclick={() => applyPreset(p)}>
            {p.label}
          </button>
        {/each}
      </div>
    {/if}

    <div class="grid-3" data-tour="conv-output-opts">
      <div class="field" style="grid-column: span 2;">
        <span class="field-label">Output Location</span>
        <div class="row">
          <CustomSelect
            value={convDestMode}
            width="170px"
            ariaLabel="Output location mode"
            options={[
              { value: 'source', label: 'Same as source' },
              { value: 'custom', label: 'Custom folder' },
            ]}
            onChange={(v) => (convDestMode = v as typeof convDestMode)}
          />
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
        <CustomSelect
          value={conflictPolicy}
          ariaLabel="Conflict policy"
          options={[
            { value: 'rename', label: 'Rename (keep both)' },
            { value: 'skip', label: 'Skip' },
            { value: 'overwrite', label: 'Overwrite' },
          ]}
          onChange={(v) => (conflictPolicy = v as typeof conflictPolicy)}
        />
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
            <CustomSelect
              value={batchApplyFormat}
              width="205px"
              ariaLabel="Batch output format"
              options={[
                { value: '', label: 'Set format for selected…' },
                ...commonBatchFormats.map((bf) => ({
                  value: bf.format,
                  label: `${bf.label} (${bf.format.toUpperCase()})`,
                })),
              ]}
              onChange={(v) => (batchApplyFormat = v)}
            />
            <button class="btn btn-sm" onclick={applyBatchFormat} disabled={!batchApplyFormat}>Apply</button>
          {/if}
          <button class="btn btn-ghost btn-sm" onclick={() => (showAdvanced = !showAdvanced)}>
            <Icon name="settings" size={13} /> {showAdvanced ? 'Hide' : 'Quality'} Options
          </button>
        </div>
        <div class="row">
          <button class="btn btn-sm" onclick={() => (localFiles = [])}>Clear List</button>
          <button
            class="btn btn-primary"
            onclick={submitLocalConversions}
            disabled={busy || !localFiles.some((f) => f.selected && f.targetFormat)}
          >
            <Icon name="swap" size={14} /> Convert Selected ({localFiles.filter((f) => f.selected && f.targetFormat).length})
          </button>
        </div>
      </div>

      <div class="table-wrap" style="max-height: 320px; overflow-y: auto;">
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
                      localFiles = localFiles.map((x) => (x.path === f.path ? { ...x, selected: chk } : x));
                    }}
                  />
                </td>
                <td class="cell-truncate" title={f.path}>
                  <div style="font-weight: 500;">{f.filename}</div>
                  {#if f.relative_subpath}
                    <div class="muted mono" style="font-size: 11px;">{f.relative_subpath}/</div>
                  {/if}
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
                    <CustomSelect
                      value={f.targetFormat}
                      width="160px"
                      compact={true}
                      ariaLabel={`Convert ${f.filename} to`}
                      options={f.valid_outputs.map((out) => ({
                        value: out.output_format,
                        label: `${out.output_format.toUpperCase()}${out.support_level === 'best_effort' ? ' (best-effort)' : ''}`,
                      }))}
                      onChange={(val) => {
                        localFiles = localFiles.map((x) => (x.path === f.path ? { ...x, targetFormat: val } : x));
                      }}
                    />
                  {:else}
                    <span class="muted">No converter available</span>
                  {/if}
                </td>
                <td class="muted" style="font-size: 11px; max-width: 240px;">
                  {#if cap?.warning}{cap.warning}
                  {:else if f.detected.extension_mismatch}{f.detected.notes[0]}
                  {:else if f.media_probe?.video_streams?.[0]}
                    {f.media_probe.video_streams[0].codec_name.toUpperCase()} {f.media_probe.video_streams[0].width}×{f.media_probe.video_streams[0].height}
                  {:else}Ready{/if}
                </td>
                <td>
                  <button
                    class="btn btn-ghost btn-sm"
                    onclick={() => (localFiles = localFiles.filter((x) => x.path !== f.path))}
                  >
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

  <div class="section-head" style="margin-bottom: -4px;" data-tour="conv-queue-section">
    <h3 class="section-title">Conversion Queue ({convertJobs.length})</h3>
    <span class="muted">
      Bounded local conversion concurrency ({settings.max_concurrent_conversions} concurrent). Originals are preserved until outputs verify complete.
    </span>
  </div>

  {#if convertJobs.length === 0}
    <div class="empty-state">
      <h3>No local conversion jobs yet</h3>
      <p>Stage files or folders above to convert formats privately on your machine.</p>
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
                aria-label="Select all conversion jobs"
              />
            </th>
            <th>File</th>
            <th>Formats</th>
            <th>Size</th>
            <th>Progress</th>
            <th>Status</th>
            <th>Actions</th>
          </tr>
        </thead>
        <tbody>
          {#each convertJobs as j (j.id)}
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
                {#if j.mode_note}<div class="muted" style="font-size: 11px;">{j.mode_note}</div>{/if}
              </td>
              <td style="white-space: nowrap;">
                <span class="badge mono">
                  {j.detected_format ? j.detected_format.toUpperCase() : '?'}
                  {#if j.target_format} → {j.target_format.toUpperCase()}{/if}
                </span>
              </td>
              <td class="muted" style="white-space: nowrap;">{formatBytes(j.downloaded_bytes)}</td>
              <td style="width: 130px;">
                {#if j.status === 'converting' && j.conversion_progress == null}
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
                    <button type="button" class="btn btn-ghost btn-sm" title="Cancel" aria-label="Cancel conversion" onclick={() => api.universalCancel(j.id)}><Icon name="x" size={13} /></button>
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
                      <button type="button" class="btn btn-ghost btn-sm" title="Details" aria-label="Toggle conversion details" onclick={() => (expandedJobId = expandedJobId === j.id ? null : j.id)}><Icon name="info" size={13} /></button>
                    {/if}
                    <button type="button" class="btn btn-ghost btn-sm" title="Remove record" aria-label="Remove conversion record" onclick={() => api.universalRemoveBulk([j.id]).then(onRefresh)}><Icon name="trash" size={13} /></button>
                  {/if}
                </div>
              </td>
            </tr>
            {#if expandedJobId === j.id}
              <tr>
                <td colspan="7" style="background: var(--bg-subtle); font-size: 11.5px;">
                  {#if j.error_message}
                    <div style="color: var(--err); margin-bottom: 4px;"><strong>Error:</strong> {j.error_message}</div>
                  {/if}
                  {#if j.warnings.length > 0}
                    <div style="color: var(--warn);"><strong>Notes:</strong> {j.warnings.join(' · ')}</div>
                  {/if}
                  {#if j.tool_used}
                    <div class="muted" style="margin-top: 2px;">
                      Engine: <span class="mono">{j.tool_used}</span> · Destination: <span class="mono">{j.output_path || j.destination_dir}</span>
                    </div>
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
