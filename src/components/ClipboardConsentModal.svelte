<script lang="ts">
  import Icon from './Icon.svelte';
  import { dialogFocusTrap } from '../lib/a11y';

  interface Props {
    onEnable: () => void;
    onNotNow: () => void;
    onOpenSettings: () => void;
  }

  let { onEnable, onNotNow, onOpenSettings }: Props = $props();
</script>

<div class="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="clip-consent-title" use:dialogFocusTrap={{ onClose: onNotNow }}>
  <div class="modal" style="width: min(460px, 100%);">
    <div class="modal-header">
      <div class="row">
        <Icon name="paste" size={16} />
        <h2 id="clip-consent-title">Intense Media Downloader — Clipboard Access</h2>
      </div>
      <button class="btn btn-ghost btn-sm" onclick={onNotNow} aria-label="Close">
        <Icon name="x" />
      </button>
    </div>
    <div class="modal-body" style="gap: 10px;">
      <p style="margin: 0; line-height: 1.55;">
        Allow Intense Media Downloader to check copied text for supported Spotify, YouTube and direct download links.
        When a supported link is detected, the application will offer to import it.
      </p>
      <p class="muted" style="margin: 0; line-height: 1.5;">
        Clipboard contents are processed locally and are not uploaded. No clipboard history is stored, and you can disable this anytime in Settings.
      </p>
    </div>
    <div class="modal-footer" style="justify-content: space-between;">
      <button class="btn btn-ghost btn-sm" onclick={onOpenSettings}>Settings</button>
      <div class="row">
        <button class="btn" onclick={onNotNow}>Not now</button>
        <button class="btn btn-primary" onclick={onEnable}>Enable</button>
      </div>
    </div>
  </div>
</div>
