<script lang="ts">
  import CustomSelect from './CustomSelect.svelte';
  import Icon from './Icon.svelte';
  import { statusLabel } from '../lib/format';
  import { isLosslessImageFormat } from '../lib/settingsDirty';
  import type { ConversionOptions } from '../lib/types';

  interface Props {
    opts: ConversionOptions;
    activeCategory: string | null;
    activeTargetFormat: string;
    onClose: () => void;
  }

  let { opts = $bindable(), activeCategory, activeTargetFormat, onClose }: Props = $props();
</script>

<section class="panel" aria-label="Conversion quality and output settings" style="display: flex; flex-direction: column; gap: 10px;">
  <div class="section-head" style="margin-bottom: 0;">
    <h3 class="section-title">
      Conversion Quality &amp; Output Settings {activeCategory ? `(${statusLabel(activeCategory)})` : ''}
    </h3>
    <button type="button" class="btn btn-ghost btn-sm" aria-label="Close conversion settings" onclick={onClose}><Icon name="x" size={13} /></button>
  </div>

  <div class="grid-4">
    {#if activeCategory === 'image' || !activeCategory}
      {@const losslessTarget = isLosslessImageFormat(activeTargetFormat)}
      <label class="field">
        <span class="field-label">
          Image Quality (1–100){losslessTarget ? ' — Lossless (not used)' : ''}
        </span>
        <input
          class="input"
          type="number"
          min="1"
          max="100"
          disabled={losslessTarget}
          bind:value={opts.image_quality}
          title={losslessTarget ? `${activeTargetFormat.toUpperCase()} is lossless; quality slider does not apply.` : 'Best quality is 100 for lossy formats (JPEG/WebP/AVIF)'}
        />
      </label>
      <label class="field">
        <span class="field-label">Width (px, optional)</span>
        <input class="input" type="number" min="1" max="8192" bind:value={opts.image_width} placeholder="Auto" />
      </label>
      <label class="field">
        <span class="field-label">Height (px, optional)</span>
        <input class="input" type="number" min="1" max="8192" bind:value={opts.image_height} placeholder="Auto" />
      </label>
      <label class="field">
        <span class="field-label">Background Color</span>
        <input class="input" type="color" bind:value={opts.background_color} style="height: 33px; padding: 2px;" />
      </label>
      <label class="check-row"><input type="checkbox" bind:checked={opts.preserve_transparency} /> Preserve transparency</label>
      <label class="check-row"><input type="checkbox" bind:checked={opts.preserve_aspect_ratio} /> Preserve aspect ratio</label>
    {/if}

    {#if activeCategory === 'video'}
      <label class="check-row" style="grid-column: span 2;">
        <input type="checkbox" bind:checked={opts.remux_if_compatible} /> Remux without re-encoding when compatible
      </label>
      <div class="field">
        <span class="field-label">Video Codec</span>
        <CustomSelect
          value={opts.video_codec ?? 'auto'}
          ariaLabel="Video codec"
          options={[
            { value: 'auto', label: 'Auto' },
            { value: 'copy', label: 'Copy (stream)' },
            { value: 'h264', label: 'H.264 (MP4 compatible)' },
            { value: 'h265', label: 'H.265 / HEVC' },
            { value: 'vp9', label: 'VP9 (WebM)' },
            { value: 'av1', label: 'AV1' },
          ]}
          onChange={(v) => (opts.video_codec = v)}
        />
      </div>
      <label class="field">
        <span class="field-label">Quality / CRF (lower = better)</span>
        <input class="input" type="number" min="0" max="51" bind:value={opts.video_crf} />
      </label>
      <div class="field">
        <span class="field-label">Resolution</span>
        <CustomSelect
          value={opts.video_resolution ?? 'original'}
          ariaLabel="Video resolution"
          options={[
            { value: 'original', label: 'Original' },
            { value: '2160', label: '2160p (4K)' },
            { value: '1440', label: '1440p' },
            { value: '1080', label: '1080p' },
            { value: '720', label: '720p' },
            { value: '480', label: '480p' },
          ]}
          onChange={(v) => (opts.video_resolution = v)}
        />
      </div>
      <label class="field">
        <span class="field-label">Frame Rate (FPS, optional)</span>
        <input class="input" type="number" min="2" max="120" bind:value={opts.video_fps} placeholder="Original" />
      </label>
      <label class="check-row"><input type="checkbox" bind:checked={opts.keep_subtitles} /> Keep subtitles</label>
      <label class="check-row"><input type="checkbox" bind:checked={opts.preserve_chapters} /> Keep chapters</label>
    {/if}

    {#if activeCategory === 'audio' || (activeCategory === 'video' && activeTargetFormat !== 'gif')}
      <div class="field">
        <span class="field-label">Audio Bitrate (kbps)</span>
        <CustomSelect
          value={String(opts.audio_bitrate_kbps)}
          ariaLabel="Audio bitrate"
          options={[
            { value: '96', label: '96 kbps' },
            { value: '128', label: '128 kbps' },
            { value: '192', label: '192 kbps' },
            { value: '256', label: '256 kbps' },
            { value: '320', label: '320 kbps' },
          ]}
          onChange={(v) => (opts.audio_bitrate_kbps = Number(v))}
        />
      </div>
      <div class="field">
        <span class="field-label">Sample Rate (Hz)</span>
        <CustomSelect
          value={opts.audio_sample_rate === null ? '' : String(opts.audio_sample_rate)}
          ariaLabel="Sample rate"
          options={[
            { value: '', label: 'Original' },
            { value: '44100', label: '44100 Hz' },
            { value: '48000', label: '48000 Hz' },
          ]}
          onChange={(v) => (opts.audio_sample_rate = v ? Number(v) : null)}
        />
      </div>
      <label class="check-row"><input type="checkbox" bind:checked={opts.preserve_metadata} /> Preserve metadata</label>
    {/if}

    {#if activeCategory === 'document'}
      <label class="check-row"><input type="checkbox" bind:checked={opts.doc_standalone_html} /> Standalone HTML styling</label>
      <label class="check-row"><input type="checkbox" bind:checked={opts.doc_sanitize_html} /> Sanitize embedded HTML/scripts</label>
    {/if}

    {#if activeCategory === 'archive'}
      <label class="field">
        <span class="field-label">Compression Level (0–9)</span>
        <input class="input" type="number" min="0" max="9" bind:value={opts.compression_level} />
      </label>
      <label class="check-row"><input type="checkbox" bind:checked={opts.preserve_dir_structure} /> Preserve directory structure</label>
      <label class="field">
        <span class="field-label">Password (7Z only, optional)</span>
        <input class="input" type="password" bind:value={opts.archive_password} placeholder="Leave blank if none" />
      </label>
    {/if}
  </div>
</section>
