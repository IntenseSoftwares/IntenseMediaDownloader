<script lang="ts">
  import { onMount } from 'svelte';
  import { open } from '@tauri-apps/plugin-dialog';
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import CustomSelect from '../components/CustomSelect.svelte';
  import Icon from '../components/Icon.svelte';
  import { api, onBulkImportUpdated } from '../lib/api';
  import { formatDuration, formatTimeShort, providerLabel } from '../lib/format';
  import type {
    AppSettings,
    BulkDuplicateMode,
    BulkExtractResult,
    BulkImportItem,
    BulkImportRecord,
    DownloadMode,
    TransferQueueItem,
  } from '../lib/types';

  interface Props {
    settings: AppSettings;
    incomingFilePath?: string;
    onClearIncomingFile?: () => void;
    onSettingsChange: (next: AppSettings) => Promise<void>;
    onQueued: () => Promise<void>;
    onNavigateDownloads: () => void;
    onStartTutorial?: () => void;
    onSendToDevice?: (items: TransferQueueItem[], sourceLabel: string) => void;
  }

  let {
    settings,
    incomingFilePath = '',
    onClearIncomingFile,
    onSettingsChange,
    onQueued,
    onNavigateDownloads,
    onStartTutorial,
    onSendToDevice,
  }: Props = $props();

  type InputTab = 'file' | 'paste' | 'history';

  let activeTab = $state<InputTab>('file');
  let mode = $state<DownloadMode>('audio');
  let modeInitialized = false;
  $effect(() => {
    if (!modeInitialized) {
      mode = settings.default_mode;
      modeInitialized = true;
    }
  });

  // Input state
  let pasteText = $state('');
  let lastSourceLabel = $state('');
  let lastSourceType = $state('');
  let lastSourcePath = $state('');
  let chatTitle = $state<string | null>(null);
  let activeImportId = $state<string | null>(null);
  let isReopenedBatch = $state(false);
  let duplicateMode = $state<BulkDuplicateMode>('skip_duplicates');
  let statusFilter = $state<'all' | 'valid' | 'duplicate' | 'queued' | 'failed'>('all');

  // Preview items
  let items = $state<BulkImportItem[]>([]);
  let warnings = $state<string[]>([]);
  let messagesScanned = $state(0);
  let messagesSkipped = $state(0);
  let hasExtraction = $state(false);

  // Operational state
  let extracting = $state(false);
  let resolvingMeta = $state(false);
  let submitting = $state(false);
  let errorMsg = $state('');
  let statusMsg = $state('');
  let showDownloadsCta = $state(false);
  let metaCancelToken = 0;

  // Import history state
  let history = $state<BulkImportRecord[]>([]);
  let loadingHistory = $state(false);
  let confirmAction = $state<{
    title: string;
    message: string;
    detail: string;
    confirmLabel: string;
    run: () => Promise<void>;
  } | null>(null);

  // Handle dropped file path forwarded from App.svelte
  $effect(() => {
    if (incomingFilePath) {
      const p = incomingFilePath;
      onClearIncomingFile?.();
      activeTab = 'file';
      void extractFromPath(p);
    }
  });

  function applyExtractResult(res: BulkExtractResult, sourcePath = '') {
    activeImportId = null;
    isReopenedBatch = false;
    lastSourceLabel = res.source_label;
    lastSourceType = res.source_type;
    lastSourcePath = sourcePath;
    chatTitle = res.chat_title;
    messagesScanned = res.messages_scanned;
    messagesSkipped = res.messages_skipped;
    warnings = res.warnings;
    items = res.items;
    hasExtraction = true;
    statusFilter = 'all';
    showDownloadsCta = false;
    errorMsg = '';

    if (res.supported_count === 0 && res.unsupported_count === 0) {
      statusMsg = 'No valid HTTP/HTTPS or Spotify links were found in this source.';
    } else if (res.supported_count === 0) {
      statusMsg = `Found ${res.unsupported_count} unsupported link(s), but no supported links.`;
    } else {
      statusMsg = `Extracted ${res.supported_count} link(s) across all providers (${res.valid_count} ready, ${res.duplicate_count} duplicate, ${res.unsupported_count} unsupported).`;
    }
  }

  async function extractFromPath(path: string) {
    if (!path.trim()) return;
    metaCancelToken++;
    resolvingMeta = false;
    extracting = true;
    errorMsg = '';
    statusMsg = '';
    try {
      const res = await api.bulkExtractFromPath(path, mode);
      applyExtractResult(res, path);
    } catch (e) {
      errorMsg = String(e);
    } finally {
      extracting = false;
    }
  }

  async function pickExportFile() {
    const selected = await open({
      multiple: false,
      filters: [
        {
          name: 'Telegram Exports & Link Lists',
          extensions: ['zip', 'html', 'htm', 'json', 'txt', 'md', 'csv'],
        },
      ],
    });
    if (typeof selected === 'string') {
      await extractFromPath(selected);
    }
  }

  async function pickExportFolder() {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === 'string') {
      await extractFromPath(selected);
    }
  }

  async function pasteFromClipboard() {
    errorMsg = '';
    try {
      const txt = (await api.readClipboardText()) ?? '';
      if (!txt.trim()) {
        statusMsg = 'Clipboard is empty or does not contain plain text.';
        return;
      }
      pasteText = txt;
      statusMsg = 'Pasted text from clipboard. Click Extract Links to inspect.';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function extractFromPasted() {
    if (!pasteText.trim()) {
      errorMsg = 'Paste a paragraph, Telegram messages, or URLs first.';
      return;
    }
    metaCancelToken++;
    resolvingMeta = false;
    extracting = true;
    errorMsg = '';
    statusMsg = '';
    try {
      const res = await api.bulkExtractFromText(pasteText, mode, 'Pasted text');
      applyExtractResult(res, '');
    } catch (e) {
      errorMsg = String(e);
    } finally {
      extracting = false;
    }
  }

  async function setMode(nextMode: DownloadMode) {
    if (nextMode === mode) return;
    mode = nextMode;
    errorMsg = '';
    // Re-classify existing input cleanly if available and not a reopened historical batch.
    if (!isReopenedBatch && hasExtraction) {
      if (lastSourcePath) {
        await extractFromPath(lastSourcePath);
      } else if (pasteText.trim()) {
        await extractFromPasted();
      }
    }
  }

  async function browseOutputDir() {
    const selected = await open({ directory: true, defaultPath: settings.output_dir });
    if (typeof selected === 'string') {
      const recent = [selected, ...(settings.recent_output_dirs || []).filter((d) => d !== selected)].slice(0, 8);
      await onSettingsChange({ ...settings, output_dir: selected, recent_output_dirs: recent });
    }
  }

  async function resolveMissingMetadata(onlyFailed = false) {
    const targets = items
      .filter((it) => {
        if (it.status === 'unsupported') return false;
        if (onlyFailed) return !it.title && !!it.error_message;
        return !it.title;
      })
      .map((it) => it.item_id);

    if (targets.length === 0) {
      statusMsg = 'All supported entries already have metadata resolved.';
      return;
    }

    const token = ++metaCancelToken;
    resolvingMeta = true;
    errorMsg = '';
    statusMsg = `Resolving metadata for ${targets.length} item(s)…`;

    const concurrency = 3;
    let cursor = 0;
    let done = 0;

    async function worker() {
      while (cursor < targets.length && token === metaCancelToken) {
        const idx = cursor++;
        const id = targets[idx];
        const current = items.find((x) => x.item_id === id);
        if (!current) continue;
        const prevStatus = current.status;
        items = items.map((x) =>
          x.item_id === id ? { ...x, status: 'resolving', error_message: null } : x,
        );
        try {
          const resolved = await api.bulkResolveItemMetadata(current, mode);
          if (token !== metaCancelToken) return;
          items = items.map((x) => {
            if (x.item_id !== id) return x;
            const keepStatus =
              resolved.status === 'unsupported'
                ? 'unsupported'
                : prevStatus === 'resolving'
                  ? 'valid'
                  : prevStatus;
            return {
              ...resolved,
              status: keepStatus,
              selected: resolved.status === 'unsupported' ? false : x.selected,
            };
          });
        } catch (e) {
          if (token !== metaCancelToken) return;
          items = items.map((x) =>
            x.item_id === id
              ? { ...x, status: prevStatus, error_message: String(e) }
              : x,
          );
        }
        done++;
        statusMsg = `Resolved metadata ${done} / ${targets.length}…`;
      }
    }

    await Promise.all(Array.from({ length: Math.min(concurrency, targets.length) }, () => worker()));
    if (token === metaCancelToken) {
      resolvingMeta = false;
      const resolvedCount = items.filter((it) => it.status !== 'unsupported' && !!it.title).length;
      statusMsg = `Metadata check finished (${resolvedCount} of ${supportedItems.length} item(s) have titles).`;
    }
  }

  function selectAllSupported() {
    items = items.map((it) =>
      it.status === 'unsupported' ? it : { ...it, selected: true },
    );
  }

  function selectAllValidOnly() {
    items = items.map((it) =>
      it.status === 'unsupported'
        ? it
        : { ...it, selected: it.status === 'valid' },
    );
  }

  function deselectAll() {
    items = items.map((it) => ({ ...it, selected: false }));
  }

  function toggleOne(itemId: string) {
    items = items.map((it) =>
      it.item_id === itemId && it.status !== 'unsupported'
        ? { ...it, selected: !it.selected }
        : it,
    );
  }

  function removeSelected() {
    const before = items.length;
    items = items.filter((it) => !it.selected);
    const removed = before - items.length;
    if (removed > 0) {
      statusMsg = `Removed ${removed} selected entry(s) from preview.`;
    }
  }

  function removeDuplicates() {
    const before = items.length;
    items = items.filter((it) => it.status !== 'duplicate');
    const removed = before - items.length;
    statusMsg = removed > 0 ? `Removed ${removed} duplicate entry(s).` : 'No duplicate entries to remove.';
  }

  function clearImport() {
    metaCancelToken++;
    resolvingMeta = false;
    items = [];
    warnings = [];
    chatTitle = null;
    lastSourceLabel = '';
    lastSourceType = '';
    lastSourcePath = '';
    activeImportId = null;
    isReopenedBatch = false;
    messagesScanned = 0;
    messagesSkipped = 0;
    hasExtraction = false;
    showDownloadsCta = false;
    errorMsg = '';
    statusMsg = '';
  }

  async function submitQueue(useAllValid: boolean) {
    if (items.length === 0) return;
    let payloadItems = items;
    if (useAllValid) {
      payloadItems = items.map((it) => ({
        ...it,
        selected: it.status === 'valid',
      }));
      items = payloadItems;
    }
    const chosenCount = payloadItems.filter((it) => it.selected && it.status !== 'unsupported').length;
    if (chosenCount === 0) {
      errorMsg = 'Select at least one supported entry to add to the queue.';
      return;
    }

    submitting = true;
    errorMsg = '';
    statusMsg = `Queueing ${chosenCount} item(s) through the scheduler…`;
    showDownloadsCta = false;
    try {
      const res = await api.bulkSubmitImport({
        import_id: activeImportId,
        source_type: lastSourceType || 'pasted_text',
        source_label: lastSourceLabel || 'Bulk Import',
        chat_title: chatTitle,
        media_mode: mode,
        duplicate_mode: duplicateMode,
        items: payloadItems,
      });
      activeImportId = res.import_record.import_id;
      items = res.items;
      warnings = res.warnings;
      showDownloadsCta = res.queued_jobs > 0;
      const parts = [`Queued ${res.queued_items} item(s) (${res.queued_jobs} download job(s))`];
      if (res.skipped_active > 0) parts.push(`${res.skipped_active} already active`);
      if (res.skipped_duplicates > 0) parts.push(`${res.skipped_duplicates} duplicate skipped`);
      if (res.failed_items > 0) parts.push(`${res.failed_items} failed`);
      statusMsg = `${parts.join(' · ')}.`;
      await onQueued();
      await loadHistory();
    } catch (e) {
      errorMsg = String(e);
    } finally {
      submitting = false;
    }
  }

  async function loadHistory() {
    loadingHistory = true;
    try {
      history = await api.bulkListImports(100);
    } catch {
      history = [];
    } finally {
      loadingHistory = false;
    }
  }

  async function reopenImport(importId: string) {
    errorMsg = '';
    statusMsg = '';
    try {
      const detail = await api.bulkGetImport(importId);
      if (!detail) {
        errorMsg = 'Import batch no longer exists.';
        return;
      }
      metaCancelToken++;
      resolvingMeta = false;
      activeImportId = detail.record.import_id;
      isReopenedBatch = true;
      mode = detail.record.media_mode;
      lastSourceType = detail.record.source_type;
      lastSourceLabel = detail.record.source_label;
      lastSourcePath = '';
      chatTitle = detail.record.chat_title;
      messagesScanned = 0;
      messagesSkipped = 0;
      warnings = [];
      items = detail.items.map((it) => ({ ...it, selected: false }));
      hasExtraction = true;
      statusFilter = 'all';
      showDownloadsCta = detail.record.active_count > 0;
      activeTab = 'file';
      statusMsg = `Opened previous import "${detail.record.chat_title || detail.record.source_label}" (${detail.record.completed_count} completed, ${detail.record.active_count} active, ${detail.record.failed_count} failed). Active jobs will never be duplicated.`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  function askDeleteImport(rec: BulkImportRecord) {
    confirmAction = {
      title: 'Delete Import History Entry',
      message: `Remove "${rec.chat_title || rec.source_label}" from import history?`,
      detail: 'Only the import history record is deleted. Download history, active queue jobs, and downloaded media files on disk are NEVER removed.',
      confirmLabel: 'Delete Record',
      run: async () => {
        await api.bulkDeleteImports([rec.import_id]);
        if (activeImportId === rec.import_id) {
          activeImportId = null;
        }
        await loadHistory();
      },
    };
  }

  function askClearImportHistory() {
    if (history.length === 0) return;
    confirmAction = {
      title: 'Clear Import History',
      message: `Clear all ${history.length} import history record(s)?`,
      detail: 'Clearing import history does NOT delete download history, active jobs, your music library, or any downloaded files on disk.',
      confirmLabel: `Clear ${history.length} record(s)`,
      run: async () => {
        await api.bulkClearImports();
        history = [];
        activeImportId = null;
        statusMsg = 'Cleared import history. Downloaded files and download history were kept untouched.';
      },
    };
  }

  function sourceTypeLabel(st: string): string {
    switch (st) {
      case 'telegram_zip': return 'Telegram ZIP';
      case 'telegram_folder': return 'Telegram Folder';
      case 'telegram_html': return 'Telegram HTML';
      case 'telegram_json': return 'Telegram JSON';
      case 'text_file': return 'Text File';
      case 'pasted_text': return 'Pasted Text';
      default: return st;
    }
  }

  function itemStatusLabel(status: string): string {
    switch (status) {
      case 'valid': return 'Valid';
      case 'resolving': return 'Resolving…';
      case 'unsupported': return 'Unsupported';
      case 'duplicate': return 'Duplicate';
      case 'queued': return 'Queued';
      case 'skipped': return 'Skipped';
      case 'completed': return 'Completed';
      case 'failed': return 'Failed';
      case 'needs_review': return 'Needs Review';
      case 'needs_authorization': return 'Needs Auth';
      default: return status;
    }
  }

  function itemStatusBadgeClass(status: string): string {
    switch (status) {
      case 'valid':
      case 'completed':
        return 'badge-ok';
      case 'resolving':
      case 'queued':
        return 'badge-info';
      case 'duplicate':
      case 'skipped':
      case 'needs_review':
      case 'needs_authorization':
        return 'badge-warn';
      case 'unsupported':
      case 'failed':
        return 'badge-err';
      default:
        return '';
    }
  }

  let supportedItems = $derived(items.filter((it) => it.status !== 'unsupported'));
  let unsupportedItems = $derived(items.filter((it) => it.status === 'unsupported'));
  let validCount = $derived(items.filter((it) => it.status === 'valid').length);
  let duplicateCount = $derived(items.filter((it) => it.status === 'duplicate').length);
  let selectedSupportedCount = $derived(
    supportedItems.filter((it) => it.selected).length,
  );
  let filteredSupported = $derived.by(() => {
    switch (statusFilter) {
      case 'valid':
        return supportedItems.filter((it) => it.status === 'valid');
      case 'duplicate':
        return supportedItems.filter((it) => it.status === 'duplicate' || it.status === 'skipped');
      case 'queued':
        return supportedItems.filter((it) => ['queued', 'completed', 'resolving'].includes(it.status));
      case 'failed':
        return supportedItems.filter((it) => ['failed', 'needs_review', 'needs_authorization'].includes(it.status));
      default:
        return supportedItems;
    }
  });
  let allFilteredSelected = $derived(
    filteredSupported.length > 0 && filteredSupported.every((it) => it.selected),
  );

  function toggleAllFiltered(checked: boolean) {
    const visibleIds = new Set(filteredSupported.map((it) => it.item_id));
    items = items.map((it) =>
      visibleIds.has(it.item_id) ? { ...it, selected: checked } : it,
    );
  }

  onMount(() => {
    void loadHistory();
    let unlisten: (() => void) | null = null;
    onBulkImportUpdated(() => {
      void loadHistory();
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      metaCancelToken++;
      unlisten?.();
    };
  });
</script>

<div class="page-header" data-tour="bulk-header">
  <div>
    <h1 class="page-title">Bulk Import</h1>
    <p class="page-subtitle">Extract Spotify, YouTube, Instagram, Threads, Facebook, M3U8, direct files, and webpages from exports or text</p>
  </div>
  <div class="row">
    {#if onStartTutorial}
      <button class="btn btn-ghost btn-sm" onclick={onStartTutorial} title="Open Bulk Import tutorial">
        <Icon name="help" size={14} /> Tutorial
      </button>
    {/if}
    <div class="segmented" role="group" aria-label="Import download mode" data-tour="bulk-mode-toggle">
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
  <!-- Input Panel -->
  <section class="panel" style="display: flex; flex-direction: column; gap: 12px;" data-tour="bulk-drop-or-text">
    <div class="row" style="justify-content: space-between; flex-wrap: wrap;">
      <div class="segmented" role="tablist" aria-label="Import source" data-tour="bulk-source-tabs">
        <button role="tab" aria-selected={activeTab === 'file'} class:active={activeTab === 'file'} onclick={() => (activeTab = 'file')}>
          <Icon name="upload" size={13} /> Import File
        </button>
        <button role="tab" aria-selected={activeTab === 'paste'} class:active={activeTab === 'paste'} onclick={() => (activeTab = 'paste')}>
          <Icon name="paste" size={13} /> Paste Text / Links
        </button>
        <button role="tab" aria-selected={activeTab === 'history'} class:active={activeTab === 'history'} data-tour="bulk-history-tab" onclick={() => { activeTab = 'history'; loadHistory(); }}>
          <Icon name="history" size={13} /> Import History{#if history.length > 0} ({history.length}){/if}
        </button>
      </div>
      <span class="muted" style="font-size: 11.5px;">
        <Icon name="shield" size={12} /> Local-only parsing · Scripts never executed
      </span>
    </div>

    {#if activeTab === 'file'}
      <div class="bulk-dropzone">
        <div style="font-weight: 600; font-size: 13.5px;">Drop a Telegram export ZIP here, or choose a file or folder</div>
        <div class="muted" style="max-width: 560px;">
          Supports Telegram Desktop HTML export ZIPs, extracted HTML folders, JSON exports (<code>result.json</code>), and plain-text / Markdown / CSV link lists.
        </div>
        <div class="row-wrap" style="justify-content: center; margin-top: 6px;">
          <button class="btn btn-primary" onclick={pickExportFile} disabled={extracting || submitting}>
            <Icon name="file" size={14} /> {extracting ? 'Extracting…' : 'Select Export File'}
          </button>
          <button class="btn" onclick={pickExportFolder} disabled={extracting || submitting}>
            <Icon name="folder" size={14} /> Select HTML Folder
          </button>
        </div>
      </div>
    {:else if activeTab === 'paste'}
      <div style="display: flex; flex-direction: column; gap: 10px;">
        <div class="row" style="justify-content: space-between;">
          <span class="muted">Paste ordinary paragraphs, copied Telegram messages, Markdown links, or multiple URLs.</span>
          <div class="row">
            <button class="btn btn-sm" onclick={pasteFromClipboard}>
              <Icon name="paste" size={13} /> Paste
            </button>
            {#if pasteText}
              <button class="btn btn-ghost btn-sm" onclick={() => (pasteText = '')}>Clear</button>
            {/if}
          </div>
        </div>
        <textarea
          class="textarea"
          style="min-height: 118px;"
          bind:value={pasteText}
          placeholder={'Paste paragraphs with mixed links:\nhttps://open.spotify.com/track/...\nhttps://music.youtube.com/watch?v=...\nhttps://www.instagram.com/reel/...\nhttps://www.threads.net/@user/post/...\nhttps://cdn.example.com/stream.m3u8\nhttps://example.com/document.pdf'}
          aria-label="Paste text or multiple URLs"
        ></textarea>
        <div class="row" style="justify-content: flex-end;">
          <button class="btn btn-primary" onclick={extractFromPasted} disabled={extracting || submitting || !pasteText.trim()}>
            <Icon name="search" size={14} /> {extracting ? 'Extracting…' : 'Extract Links'}
          </button>
        </div>
      </div>
    {:else}
      <div style="display: flex; flex-direction: column; gap: 10px;">
        <div class="row" style="justify-content: space-between;">
          <span class="muted">Past import batches store link metadata only (no full Telegram conversations).</span>
          <div class="row">
            <button class="btn btn-sm" onclick={loadHistory} disabled={loadingHistory}>
              <Icon name="refresh" size={13} /> Refresh
            </button>
            {#if history.length > 0}
              <button class="btn btn-danger btn-sm" onclick={askClearImportHistory}>
                <Icon name="trash" size={13} /> Clear Import History
              </button>
            {/if}
          </div>
        </div>

        {#if history.length === 0}
          <div class="empty-state" style="padding: 24px;">
            <h3>No import batches yet</h3>
            <p>Import a Telegram export or paste a list of links to keep a record of batch outcomes here.</p>
          </div>
        {:else}
          <div class="table-wrap">
            <table class="data-table">
              <thead>
                <tr>
                  <th>Date</th>
                  <th>Source</th>
                  <th>Found</th>
                  <th>Accepted</th>
                  <th>Skipped</th>
                  <th>Completed</th>
                  <th>Failed</th>
                  <th>Actions</th>
                </tr>
              </thead>
              <tbody>
                {#each history as rec (rec.import_id)}
                  <tr>
                    <td class="muted" style="white-space: nowrap;">{formatTimeShort(rec.updated_at)}</td>
                    <td class="cell-truncate" title={rec.chat_title || rec.source_label}>
                      <div style="font-weight: 500;">{rec.chat_title || rec.source_label}</div>
                      <div class="muted" style="font-size: 11px;">
                        {sourceTypeLabel(rec.source_type)} · {rec.media_mode.toUpperCase()}
                      </div>
                    </td>
                    <td>{rec.total_found}</td>
                    <td>{rec.accepted_count}</td>
                    <td class="muted">{rec.skipped_count}</td>
                    <td><span class="badge {rec.completed_count > 0 ? 'badge-ok' : ''}">{rec.completed_count}</span></td>
                    <td><span class="badge {rec.failed_count > 0 ? 'badge-err' : ''}">{rec.failed_count}</span></td>
                    <td>
                      <div class="row" style="gap: 4px;">
                        <button class="btn btn-sm" onclick={() => reopenImport(rec.import_id)}>Open</button>
                        <button class="btn btn-ghost btn-sm" title="Delete import record" onclick={() => askDeleteImport(rec)}>
                          <Icon name="trash" size={13} />
                        </button>
                      </div>
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      </div>
    {/if}

    {#if errorMsg}
      <div class="notice notice-err">{errorMsg}</div>
    {/if}
    {#if statusMsg}
      <div class="notice notice-ok" style="justify-content: space-between; align-items: center;">
        <span>{statusMsg}</span>
        {#if showDownloadsCta}
          <button class="btn btn-primary btn-sm" onclick={onNavigateDownloads}>View Downloads</button>
        {/if}
      </div>
    {/if}
    {#each warnings as w}
      <div class="notice notice-warn">
        <Icon name="alert" size={15} />
        <div>{w}</div>
      </div>
    {/each}
  </section>

  <!-- Import Preview & Batch Controls -->
  {#if hasExtraction && activeTab !== 'history'}
    <section class="panel" style="display: flex; flex-direction: column; gap: 12px;">
      <!-- Header & Summary Badges -->
      <div class="row-wrap" style="justify-content: space-between;">
        <div class="row-wrap" style="gap: 6px;">
          <h2 class="section-title" style="margin-right: 4px;">
            Import Preview{#if chatTitle}: {chatTitle}{/if}
          </h2>
          <span class="badge">{sourceTypeLabel(lastSourceType)}</span>
          <span class="badge badge-info">{items.length} found</span>
          <span class="badge badge-ok">{validCount} valid</span>
          {#if duplicateCount > 0}
            <span class="badge badge-warn">{duplicateCount} duplicate</span>
          {/if}
          {#if unsupportedItems.length > 0}
            <span class="badge badge-err">{unsupportedItems.length} unsupported</span>
          {/if}
          {#if messagesScanned > 0}
            <span class="muted" style="font-size: 11.5px;">
              ({messagesScanned} scanned{#if messagesSkipped > 0}, {messagesSkipped} skipped{/if})
            </span>
          {/if}
        </div>
        <button class="btn btn-ghost btn-sm" onclick={clearImport}>
          <Icon name="x" size={13} /> Clear Import
        </button>
      </div>

      <!-- Output & Duplicate Settings Strip -->
      <div class="grid-4" data-tour="bulk-output-settings">
        <div class="field" style="grid-column: span 2;">
          <span class="field-label">Output location</span>
          <div class="row">
            <input class="input" value={settings.output_dir} readonly aria-label="Bulk import output directory" />
            <button class="btn" onclick={browseOutputDir}><Icon name="folder" size={14} /> Browse</button>
          </div>
        </div>
        {#if mode === 'audio'}
          <div class="field">
            <span class="field-label">Audio format</span>
            <CustomSelect
              value={settings.audio_format}
              ariaLabel="Audio format"
              options={[
                { value: 'mp3', label: `MP3 (${settings.bitrate_kbps} kbps)` },
                { value: 'm4a', label: `M4A (${settings.bitrate_kbps} kbps)` },
                { value: 'aac', label: `AAC (${settings.bitrate_kbps} kbps)` },
                { value: 'opus', label: `OPUS (${settings.bitrate_kbps} kbps)` },
                { value: 'flac', label: 'FLAC (Lossless container)' },
                { value: 'wav', label: 'WAV' },
              ]}
              onChange={(v) => onSettingsChange({ ...settings, audio_format: v })}
            />
          </div>
        {:else}
          <div class="field">
            <span class="field-label">Video output</span>
            <CustomSelect
              value={settings.video_container}
              ariaLabel="Video container"
              options={[
                { value: 'mp4', label: `MP4 (${settings.video_resolution === 'best' ? 'Best' : `${settings.video_resolution}p`})` },
                { value: 'mkv', label: `MKV (${settings.video_resolution === 'best' ? 'Best' : `${settings.video_resolution}p`})` },
                { value: 'webm', label: `WebM (${settings.video_resolution === 'best' ? 'Best' : `${settings.video_resolution}p`})` },
              ]}
              onChange={(v) => onSettingsChange({ ...settings, video_container: v })}
            />
          </div>
        {/if}
        <div class="field">
          <span class="field-label">Duplicate handling</span>
          <CustomSelect
            value={duplicateMode}
            ariaLabel="Duplicate handling mode"
            options={[
              { value: 'skip_duplicates', label: 'Skip duplicates' },
              { value: 'only_new', label: 'Import only new' },
              { value: 'include_duplicates', label: 'Include duplicates' },
            ]}
            onChange={(v) => (duplicateMode = v as typeof duplicateMode)}
          />
        </div>
      </div>

      <!-- Preview Toolbar -->
      <div class="row-wrap" style="justify-content: space-between; gap: 8px;" data-tour="bulk-preview-toolbar">
        <div class="row-wrap" style="gap: 6px;">
          <CustomSelect
            value={statusFilter}
            width="165px"
            ariaLabel="Filter extracted entries"
            options={[
              { value: 'all', label: `All supported (${supportedItems.length})` },
              { value: 'valid', label: `Valid (${validCount})` },
              { value: 'duplicate', label: `Duplicates (${duplicateCount})` },
              { value: 'queued', label: 'Queued / Done' },
              { value: 'failed', label: 'Failed / Review' },
            ]}
            onChange={(v) => (statusFilter = v as typeof statusFilter)}
          />
          <button class="btn btn-sm" onclick={selectAllSupported} disabled={supportedItems.length === 0}>Select All</button>
          <button class="btn btn-sm" onclick={deselectAll} disabled={selectedSupportedCount === 0}>Deselect All</button>
          <button class="btn btn-sm" onclick={selectAllValidOnly} disabled={validCount === 0}>Valid Only</button>
          <button class="btn btn-sm" onclick={removeSelected} disabled={selectedSupportedCount === 0}>Remove Selected</button>
          <button class="btn btn-sm" onclick={removeDuplicates} disabled={duplicateCount === 0}>Remove Duplicates</button>
          <button class="btn btn-sm" onclick={() => resolveMissingMetadata(false)} disabled={resolvingMeta || supportedItems.length === 0}>
            <Icon name="refresh" size={13} /> {resolvingMeta ? 'Resolving…' : 'Retry Metadata'}
          </button>
        </div>

        <div class="row-wrap" style="gap: 6px;">
          {#if onSendToDevice}
            <button
              class="btn"
              disabled={supportedItems.length === 0}
              onclick={() => {
                const chosen = supportedItems.filter((it) => it.selected && /^https?:\/\//i.test(it.original_url));
                const list = (chosen.length > 0 ? chosen : supportedItems.filter((it) => /^https?:\/\//i.test(it.original_url))).map((it, i) => ({
                  item_id: `bulk_${i}`,
                  url: it.original_url,
                  title: it.title,
                  mode,
                  client_category_hint: it.route || 'bulk',
                }));
                onSendToDevice?.(list, 'Bulk Import');
              }}
            >
              <Icon name="devices" size={14} /> Send to Device
            </button>
          {/if}
          <button
            class="btn"
            onclick={() => submitQueue(false)}
            disabled={submitting || selectedSupportedCount === 0}
          >
            <Icon name="download" size={14} /> Add Selected ({selectedSupportedCount})
          </button>
          <button
            class="btn btn-primary"
            onclick={() => submitQueue(true)}
            disabled={submitting || validCount === 0}
          >
            <Icon name="download" size={14} /> {submitting ? 'Queueing…' : `Add All Valid (${validCount})`}
          </button>
        </div>
      </div>

      <!-- Compact Supported Links Table -->
      <div data-tour="bulk-preview-table">
      {#if supportedItems.length === 0}
        <div class="empty-state" style="padding: 24px;">
          <h3>No supported links found</h3>
          <p>Try selecting another export file, switching Audio/Video mode, or checking the unsupported URLs section below.</p>
        </div>
      {:else}
        <div class="table-wrap" style="max-height: 380px; overflow-y: auto;">
          <table class="data-table">
            <thead>
              <tr>
                <th style="width: 32px;">
                  <input
                    class="row-check"
                    type="checkbox"
                    checked={allFilteredSelected}
                    onchange={(e) => toggleAllFiltered((e.currentTarget as HTMLInputElement).checked)}
                    aria-label="Select all visible supported links"
                  />
                </th>
                <th style="width: 36px;">#</th>
                <th>Title</th>
                <th>Provider</th>
                <th>Type</th>
                <th>Source</th>
                <th>Status</th>
                <th>Message Date</th>
              </tr>
            </thead>
            <tbody>
              {#each filteredSupported as it (it.item_id)}
                <tr class:selected={it.selected}>
                  <td>
                    <input
                      class="row-check"
                      type="checkbox"
                      checked={it.selected}
                      onchange={() => toggleOne(it.item_id)}
                      aria-label={`Select item ${it.item_order}`}
                    />
                  </td>
                  <td class="muted">{it.item_order}</td>
                  <td class="cell-truncate" style="max-width: 220px;" title={it.title || ''}>
                    {#if it.title}
                      <div style="font-weight: 500;">{it.title}</div>
                      {#if it.artist || it.duration_seconds}
                        <div class="muted" style="font-size: 11px;">
                          {it.artist || ''}{#if it.artist && it.duration_seconds} · {/if}{#if it.duration_seconds}{formatDuration(it.duration_seconds)}{/if}
                        </div>
                      {/if}
                    {:else}
                      <span class="muted">{it.status === 'resolving' ? 'Resolving…' : 'Pending resolution'}</span>
                    {/if}
                  </td>
                  <td style="white-space: nowrap;">{providerLabel(it.provider)}</td>
                  <td><span class="badge">{it.display_type}</span></td>
                  <td class="cell-truncate mono" style="max-width: 260px;" title={it.original_url}>
                    {it.original_url}
                  </td>
                  <td>
                    <span class="badge {itemStatusBadgeClass(it.status)}" title={it.duplicate_reason || it.error_message || ''}>
                      {itemStatusLabel(it.status)}
                    </span>
                    {#if it.duplicate_reason}
                      <div class="muted" style="font-size: 10.5px; margin-top: 2px;">{it.duplicate_reason}</div>
                    {:else if it.error_message}
                      <div style="color: var(--err); font-size: 10.5px; margin-top: 2px; max-width: 180px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;" title={it.error_message}>
                        {it.error_message}
                      </div>
                    {/if}
                  </td>
                  <td class="muted" style="white-space: nowrap; font-size: 11px;">
                    {it.message_date || '—'}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
      </div>

      <!-- Separate Unsupported URLs Table -->
      {#if unsupportedItems.length > 0}
        <div style="margin-top: 4px; display: flex; flex-direction: column; gap: 6px;">
          <div class="row" style="justify-content: space-between;">
            <span class="field-label" style="color: var(--err);">
              Unsupported URLs ({unsupportedItems.length}) — not added to download queue
            </span>
          </div>
          <div class="table-wrap" style="max-height: 160px; overflow-y: auto;">
            <table class="data-table">
              <thead>
                <tr>
                  <th>Host</th>
                  <th>Source URL</th>
                  <th>Reason</th>
                  <th>Message Date</th>
                </tr>
              </thead>
              <tbody>
                {#each unsupportedItems as u (u.item_id)}
                  <tr>
                    <td><span class="badge badge-err">{u.provider}</span></td>
                    <td class="cell-truncate mono" style="max-width: 300px;" title={u.original_url}>{u.original_url}</td>
                    <td class="muted">{u.error_message || 'Unsupported URL'}</td>
                    <td class="muted" style="white-space: nowrap; font-size: 11px;">{u.message_date || '—'}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        </div>
      {/if}
    </section>
  {/if}
</div>

{#if confirmAction}
  <ConfirmDialog
    title={confirmAction.title}
    message={confirmAction.message}
    detail={confirmAction.detail}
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
