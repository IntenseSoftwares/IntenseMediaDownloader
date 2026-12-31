<script lang="ts">
  import imdIcon from '../assets/imd-icon.svg';
  import Icon from './Icon.svelte';
  import { dialogFocusTrap } from '../lib/a11y';

  interface Props {
    onStart: () => void;
    onSkip: () => void;
  }

  let { onStart, onSkip }: Props = $props();
</script>

<div class="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="welcome-tour-title" use:dialogFocusTrap={{ onClose: onSkip }}>
  <div class="modal" style="width: min(460px, 100%);">
    <div class="modal-header" style="border-bottom: none; padding-bottom: 6px;">
      <div class="row" style="gap: 10px;">
        <img src={imdIcon} alt="" style="width: 34px; height: 34px; border-radius: 7px;" />
        <div>
          <h2 id="welcome-tour-title" style="margin: 0; font-size: 16px;">Welcome to Intense Media Downloader</h2>
          <div class="muted" style="font-size: 11.5px;">by Intense Softwares</div>
        </div>
      </div>
      <button class="btn btn-ghost btn-sm" onclick={onSkip} aria-label="Skip welcome prompt">
        <Icon name="x" size={14} />
      </button>
    </div>

    <div class="modal-body" style="padding-top: 6px;">
      <p style="margin: 0; font-size: 13.5px; color: var(--text-primary);">
        Would you like a quick tour of the application?
      </p>
      <p class="muted" style="margin: 6px 0 0; line-height: 1.5;">
        We'll walk through Music &amp; Video, Bulk Import, Social Media, Universal Downloader, M3U8 &amp; Direct, Unified Downloads (Active, Completed &amp; All), Failed, Music Library, and Settings in top-to-bottom order. You can launch any page tutorial later from its <strong>Tutorial</strong> button or <strong>Settings → Tutorials &amp; Help</strong>.
      </p>
    </div>

    <div class="modal-footer" style="justify-content: flex-end;">
      <button class="btn" onclick={onSkip}>Skip for Now</button>
      <button class="btn btn-primary" onclick={onStart}>
        <Icon name="compass" size={14} /> Start Tutorial
      </button>
    </div>
  </div>
</div>
