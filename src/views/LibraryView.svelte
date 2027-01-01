<script lang="ts">
  import { open, ask } from '@tauri-apps/plugin-dialog';
  import CustomSelect from '../components/CustomSelect.svelte';
  import Icon from '../components/Icon.svelte';
  import TrackEditorModal from '../components/TrackEditorModal.svelte';
  import { api } from '../lib/api';
  import { formatDuration } from '../lib/format';
  import type { DuplicateGroup, LibraryEntry, TrackMetadata } from '../lib/types';

  interface Props {
    defaultDir: string;
    onStartTutorial?: () => void;
  }
  let { defaultDir, onStartTutorial }: Props = $props();

  let entries = $state<LibraryEntry[]>([]);
  let duplicates = $state<DuplicateGroup[] | null>(null);
  let search = $state('');
  let formatFilter = $state('all');
  let onlyIssues = $state(false);
  let scanning = $state(false);
  let editing = $state<LibraryEntry | null>(null);
  let notice = $state('');

  $effect(() => {
    api.listLibrary().then((res) => (entries = res)).catch(() => {});
  });

  let filtered = $derived.by(() => {
    const q = search.trim().toLowerCase();
    return entries.filter((e) => {
      if (formatFilter !== 'all' && e.format !== formatFilter) return false;
      if (onlyIssues && e.metadata_issues.length === 0) return false;
      if (q && !`${e.title} ${e.artist} ${e.album} ${e.file_name}`.toLowerCase().includes(q)) return false;
      return true;
    });
  });

  async function scanFolder(pick = false) {
    let dir = defaultDir;
    if (pick) {
      const selected = await open({ directory: true, defaultPath: defaultDir });
      if (typeof selected !== 'string') return;
      dir = selected;
    }
    scanning = true;
    duplicates = null;
    notice = '';
    try {
      entries = await api.scanLibrary(dir);
      notice = `Scanned ${entries.length} audio file(s) in ${dir}.`;
    } catch (e) {
      notice = `Scan failed: ${e}`;
    } finally {
      scanning = false;
    }
  }

  async function checkDuplicates() {
    duplicates = await api.detectLibraryDuplicates();
  }

  async function saveTags(track: TrackMetadata, artworkSource: string | null, confirmed: boolean) {
    if (!editing) return;
    const res = await api.updateLibraryTags(editing.file_path, track, artworkSource, confirmed);
    entries = await api.listLibrary();
    notice = res.ok ? `Tags updated and verified for ${editing.file_name}.` : `Verification warning: ${res.errors.join('; ')}`;
  }

  async function repairEntry(entry: LibraryEntry) {
    const ok = await ask(
      `Enrich and overwrite missing metadata/artwork for:\n${entry.file_name}?`,
      { title: 'Confirm Metadata Repair', kind: 'warning' },
    );
    if (!ok) return;
    const res = await api.repairLibraryEntry(entry, true);
    entries = await api.listLibrary();
    notice = res.ok ? `Repaired metadata for ${entry.file_name}.` : res.errors.join('; ');
  }

  async function renameEntry(entry: LibraryEntry) {
    const ok = await ask(
      `Rename file on disk from its embedded tags?\n${entry.file_name}`,
      { title: 'Confirm Rename', kind: 'warning' },
    );
    if (!ok) return;
    const newPath = await api.renameLibraryFile(entry, null, true);
    entries = await api.listLibrary();
    notice = `Renamed to ${newPath}`;
  }
</script>

<div class="page-header" data-tour="lib-header">
  <div>
    <h1 class="page-title">Music Library</h1>
    <p class="page-subtitle">{entries.length} indexed audio file(s) · Existing files are never modified without confirmation</p>
  </div>
  <div class="row" data-tour="lib-actions">
    {#if onStartTutorial}
      <button class="btn btn-ghost btn-sm" onclick={onStartTutorial} title="Open Music Library tutorial">
        <Icon name="help" size={14} /> Tutorial
      </button>
    {/if}
    <button class="btn" data-tour="lib-dups-btn" onclick={checkDuplicates} disabled={entries.length === 0}>Find Duplicates</button>
    <button class="btn" onclick={() => scanFolder(true)} disabled={scanning}>Choose Folder…</button>
    <button class="btn btn-primary" onclick={() => scanFolder(false)} disabled={scanning}>
      <Icon name="refresh" size={14} /> {scanning ? 'Scanning…' : 'Scan Library'}
    </button>
  </div>
</div>

<div class="page-body">
  {#if notice}
    <div class="notice notice-info">{notice}</div>
  {/if}

  <div class="row" data-tour="lib-filters">
    <input class="input" style="max-width: 300px;" aria-label="Search music library" bind:value={search} placeholder="Search title, artist, album…" />
    <CustomSelect
      value={formatFilter}
      width="145px"
      ariaLabel="Filter by audio format"
      options={[
        { value: 'all', label: 'All formats' },
        { value: 'mp3', label: 'MP3' },
        { value: 'm4a', label: 'M4A' },
        { value: 'aac', label: 'AAC' },
        { value: 'opus', label: 'OPUS' },
        { value: 'flac', label: 'FLAC' },
        { value: 'wav', label: 'WAV' },
      ]}
      onChange={(v) => (formatFilter = v)}
    />
    <label class="check-row">
      <input type="checkbox" bind:checked={onlyIssues} />
      <span>Only files with missing tags / artwork</span>
    </label>
  </div>

  {#if duplicates !== null}
    <section class="panel">
      <div class="section-head">
        <h2 class="section-title">Duplicate Detection ({duplicates.length} group(s))</h2>
        <button class="btn btn-ghost btn-sm" onclick={() => (duplicates = null)}>Dismiss</button>
      </div>
      {#if duplicates.length === 0}
        <div class="muted">No duplicate fingerprints or matching artist/title pairs found.</div>
      {:else}
        {#each duplicates as g}
          <div style="margin-bottom: 10px;">
            <div style="font-weight: 600; font-size: 12px; margin-bottom: 4px;">{g.reason}</div>
            {#each g.entries as de}
              <div class="mono muted" style="font-size: 11.5px;">• {de.file_path}</div>
            {/each}
          </div>
        {/each}
      {/if}
    </section>
  {/if}

  <div data-tour="lib-list-section">
  {#if filtered.length === 0}
    <div class="empty-state">
      <h3>No audio files indexed</h3>
      <p>Click "Scan Library" to inspect your download folder with FFprobe and tag read-back.</p>
    </div>
  {:else}
    <div class="table-wrap">
      <table class="data-table">
        <thead>
          <tr><th>Title</th><th>Artist</th><th>Album</th><th>Format</th><th>Duration</th><th>Issues</th><th>Actions</th></tr>
        </thead>
        <tbody>
          {#each filtered as entry (entry.file_path)}
            <tr>
              <td class="cell-truncate" title={entry.file_name}>{entry.title || entry.file_name}</td>
              <td class="cell-truncate muted">{entry.artist || '—'}</td>
              <td class="cell-truncate muted">{entry.album || '—'}</td>
              <td>
                <span class="badge">{entry.format.toUpperCase()}</span>
                {#if entry.is_lossless}
                  <span class="badge badge-ok">Lossless</span>
                {:else if entry.bitrate_kbps}
                  <span class="muted" style="font-size: 11px;">{Math.round(entry.bitrate_kbps)}k</span>
                {/if}
              </td>
              <td class="muted">{formatDuration(entry.duration_seconds)}</td>
              <td>
                {#if entry.metadata_issues.length === 0}
                  <span class="badge badge-ok">Clean</span>
                {:else}
                  <span class="badge badge-warn" title={entry.metadata_issues.join(', ')}>{entry.metadata_issues.length} issue(s)</span>
                {/if}
              </td>
              <td>
                <div class="row" style="gap: 4px;">
                  <button type="button" class="btn btn-ghost btn-sm" title="Edit tags" aria-label="Edit tags" onclick={() => (editing = entry)}><Icon name="edit" size={13} /></button>
                  <button class="btn btn-sm" onclick={() => repairEntry(entry)}>Repair</button>
                  <button class="btn btn-sm" onclick={() => renameEntry(entry)}>Rename</button>
                  <button type="button" class="btn btn-ghost btn-sm" title="Open folder" aria-label="Open folder" onclick={() => api.openFolder(entry.file_path)}><Icon name="folder" size={13} /></button>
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

{#if editing}
  <TrackEditorModal entry={editing} onClose={() => (editing = null)} onSave={saveTags} />
{/if}
