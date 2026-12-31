<script lang="ts">
  import Icon from './Icon.svelte';
  import { dialogFocusTrap } from '../lib/a11y';

  interface Props {
    title: string;
    message: string;
    detail?: string;
    confirmLabel?: string;
    danger?: boolean;
    onConfirm: () => void;
    onCancel: () => void;
  }

  let {
    title,
    message,
    detail = '',
    confirmLabel = 'Confirm',
    danger = false,
    onConfirm,
    onCancel,
  }: Props = $props();
</script>

<div class="modal-backdrop" role="dialog" aria-modal="true" aria-label={title} use:dialogFocusTrap={{ onClose: onCancel }}>
  <div class="modal" style="width: min(460px, 100%);">
    <div class="modal-header">
      <h2>{title}</h2>
      <button class="btn btn-ghost btn-sm" onclick={onCancel} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    <div class="modal-body">
      <div style="font-size: 13px; color: var(--text-primary);">{message}</div>
      {#if detail}
        <div class="notice notice-info" style="font-size: 12px;">
          <Icon name="info" size={14} />
          <div>{detail}</div>
        </div>
      {/if}
    </div>
    <div class="modal-footer">
      <button class="btn" onclick={onCancel}>Cancel</button>
      <button class="btn {danger ? 'btn-danger-solid' : 'btn-primary'}" onclick={onConfirm}>
        {confirmLabel}
      </button>
    </div>
  </div>
</div>
