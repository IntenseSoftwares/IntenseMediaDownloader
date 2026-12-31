<script lang="ts">
  import Icon from './Icon.svelte';
  import { statusLabel } from '../lib/format';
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
      <label class="field">
        <span class="field-label">Image Quality (1–100)</span>
        <input class="input" type="number" min="1" max="100" bind:value={opts.image_quality} />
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
      <label class="field">
        <span class="field-label">Video Codec</span>
        <select class="select" bind:value={opts.video_codec}>
          <option value="auto">Auto</option>
          <option value="copy">Copy (stream)</option>
          <option value="h264">H.264 (MP4 compatible)</option>
          <option value="h265">H.265 / HEVC</option>
          <option value="vp9">VP9 (WebM)</option>
          <option value="av1">AV1</option>
        </select>
      </label>
      <label class="field">
        <span class="field-label">Quality / CRF (lower = better)</span>
        <input class="input" type="number" min="0" max="51" bind:value={opts.video_crf} />
      </label>
      <label class="field">
        <span class="field-label">Resolution</span>
        <select class="select" bind:value={opts.video_resolution}>
          <option value="original">Original</option>
          <option value="2160">2160p (4K)</option>
          <option value="1440">1440p</option>
          <option value="1080">1080p</option>
          <option value="720">720p</option>
          <option value="480">480p</option>
        </select>
      </label>
      <label class="field">
        <span class="field-label">Frame Rate (FPS, optional)</span>
        <input class="input" type="number" min="2" max="120" bind:value={opts.video_fps} placeholder="Original" />
      </label>
      <label class="check-row"><input type="checkbox" bind:checked={opts.keep_subtitles} /> Keep subtitles</label>
      <label class="check-row"><input type="checkbox" bind:checked={opts.preserve_chapters} /> Keep chapters</label>
    {/if}

    {#if activeCategory === 'audio' || (activeCategory === 'video' && activeTargetFormat !== 'gif')}
      <label class="field">
        <span class="field-label">Audio Bitrate (kbps)</span>
        <select class="select" bind:value={opts.audio_bitrate_kbps}>
          <option value={96}>96 kbps</option>
          <option value={128}>128 kbps</option>
          <option value={192}>192 kbps</option>
          <option value={256}>256 kbps</option>
          <option value={320}>320 kbps</option>
        </select>
      </label>
      <label class="field">
        <span class="field-label">Sample Rate (Hz)</span>
        <select class="select" bind:value={opts.audio_sample_rate}>
          <option value={null}>Original</option>
          <option value={44100}>44100 Hz</option>
          <option value={48000}>48000 Hz</option>
        </select>
      </label>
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
