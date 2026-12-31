<script lang="ts">
  import Icon from './Icon.svelte';
  import { dialogFocusTrap } from '../lib/a11y';
  import type { LibraryEntry, TrackMetadata } from '../lib/types';

  interface Props {
    entry: LibraryEntry;
    onClose: () => void;
    onSave: (track: TrackMetadata, artworkSource: string | null, confirmed: boolean) => Promise<void>;
  }

  let { entry, onClose, onSave }: Props = $props();

  let title = $state('');
  let artist = $state('');
  let album = $state('');
  let albumArtist = $state('');
  let trackNumber = $state('');
  let discNumber = $state('');
  let releaseDate = $state('');
  let genre = $state('');
  let composer = $state('');
  let publisher = $state('');
  let isrc = $state('');
  let artworkSource = $state('');
  let confirmed = $state(false);
  let saving = $state(false);
  let errorMsg = $state('');

  $effect(() => {
    title = entry.title;
    artist = entry.artist;
    album = entry.album;
    albumArtist = entry.album_artist;
    trackNumber = entry.track_number != null ? String(entry.track_number) : '';
    discNumber = entry.disc_number != null ? String(entry.disc_number) : '';
    releaseDate = entry.release_date;
    genre = entry.genre;
    composer = entry.composer;
    publisher = entry.publisher;
    isrc = entry.isrc;
  });

  async function submit() {
    if (!confirmed) {
      errorMsg = 'Confirm that you want to modify this existing audio file on disk.';
      return;
    }
    saving = true;
    errorMsg = '';
    try {
      const artists = artist.split(',').map((a) => a.trim()).filter(Boolean);
      const track: TrackMetadata = {
        track_key: entry.entry_id,
        title: title.trim(),
        primary_artist: artists[0] ?? artist.trim(),
        artists,
        album: album.trim() || null,
        album_artist: albumArtist.trim() || null,
        duration_seconds: entry.duration_seconds,
        track_number: trackNumber ? parseInt(trackNumber, 10) || null : null,
        total_tracks: null,
        disc_number: discNumber ? parseInt(discNumber, 10) || null : null,
        total_discs: null,
        release_year: releaseDate.match(/\d{4}/)?.[0] ? parseInt(releaseDate.match(/\d{4}/)![0], 10) : null,
        release_date: releaseDate.trim() || null,
        genre: genre.trim() || null,
        isrc: isrc.trim() || null,
        composer: composer.trim() || null,
        publisher: publisher.trim() || null,
        record_label: null,
        copyright: null,
        artwork_url: null,
        collection_position: null,
        source_ids: {},
        source_url: null,
        is_explicit: null,
        provenance: {},
        original_metadata: {},
        media_mode: 'audio',
        channel_name: null,
        playlist_title: null,
        selected_format_id: null,
        video_type: null,
      };
      await onSave(track, artworkSource.trim() || null, true);
      onClose();
    } catch (e) {
      errorMsg = String(e);
    } finally {
      saving = false;
    }
  }
</script>

<div class="modal-backdrop" role="dialog" aria-modal="true" aria-label="Edit Track Metadata" use:dialogFocusTrap={{ onClose }}>
  <div class="modal" style="width: min(680px, 100%);">
    <div class="modal-header">
      <h2>Edit Metadata — {entry.file_name}</h2>
      <button class="btn btn-ghost btn-sm" onclick={onClose} aria-label="Close"><Icon name="x" /></button>
    </div>
    <div class="modal-body">
      <div class="muted mono" style="word-break: break-all;">{entry.file_path}</div>
      {#if errorMsg}
        <div class="notice notice-err">{errorMsg}</div>
      {/if}
      <div class="grid-2">
        <label class="field"><span class="field-label">Title</span><input class="input" bind:value={title} /></label>
        <label class="field"><span class="field-label">Artist(s) (comma-separated)</span><input class="input" bind:value={artist} /></label>
        <label class="field"><span class="field-label">Album</span><input class="input" bind:value={album} /></label>
        <label class="field"><span class="field-label">Album Artist</span><input class="input" bind:value={albumArtist} /></label>
        <label class="field"><span class="field-label">Track #</span><input class="input" type="number" bind:value={trackNumber} /></label>
        <label class="field"><span class="field-label">Disc #</span><input class="input" type="number" bind:value={discNumber} /></label>
        <label class="field"><span class="field-label">Release Date / Year</span><input class="input" bind:value={releaseDate} /></label>
        <label class="field"><span class="field-label">Genre</span><input class="input" bind:value={genre} /></label>
        <label class="field"><span class="field-label">Composer</span><input class="input" bind:value={composer} /></label>
        <label class="field"><span class="field-label">Publisher / Label</span><input class="input" bind:value={publisher} /></label>
        <label class="field"><span class="field-label">ISRC</span><input class="input" bind:value={isrc} /></label>
        <label class="field"><span class="field-label">Artwork URL or Local File (optional)</span><input class="input" bind:value={artworkSource} placeholder="Leave blank to keep existing art" /></label>
      </div>
      <label class="check-row" style="margin-top: 4px;">
        <input type="checkbox" bind:checked={confirmed} />
        <span>I confirm I want to write these updated tags to the file on disk.</span>
      </label>
    </div>
    <div class="modal-footer">
      <button class="btn" onclick={onClose}>Cancel</button>
      <button class="btn btn-primary" onclick={submit} disabled={saving}>Save Tags</button>
    </div>
  </div>
</div>
