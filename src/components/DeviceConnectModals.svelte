<script lang="ts">
  import Icon from './Icon.svelte';
  import { dialogFocusTrap } from '../lib/a11y';
  import type { PendingPairingRequest, TransferRecord } from '../lib/types';

  interface Props {
    pairingRequest: PendingPairingRequest | null;
    incomingTransfer: TransferRecord | null;
    onRespondPairing: (requestId: string, accept: boolean) => Promise<void>;
    onAcceptTransfer: (transferId: string) => Promise<void>;
    onRejectTransfer: (transferId: string) => Promise<void>;
    onDismissTransfer: () => void;
  }

  let {
    pairingRequest,
    incomingTransfer,
    onRespondPairing,
    onAcceptTransfer,
    onRejectTransfer,
    onDismissTransfer,
  }: Props = $props();

  let reviewingQueue = $state(false);
  let busy = $state(false);
  let errorMsg = $state('');

  async function decidePair(accept: boolean) {
    if (!pairingRequest) return;
    busy = true;
    errorMsg = '';
    try {
      await onRespondPairing(pairingRequest.request_id, accept);
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }

  async function acceptTx() {
    if (!incomingTransfer) return;
    busy = true;
    errorMsg = '';
    try {
      await onAcceptTransfer(incomingTransfer.transfer_id);
      reviewingQueue = false;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }

  async function rejectTx() {
    if (!incomingTransfer) return;
    busy = true;
    errorMsg = '';
    try {
      await onRejectTransfer(incomingTransfer.transfer_id);
      reviewingQueue = false;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }
</script>

{#if pairingRequest && pairingRequest.direction === 'incoming' && pairingRequest.status === 'awaiting_confirmation'}
  <div class="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="dc-pair-title" use:dialogFocusTrap={{ onClose: () => decidePair(false) }}>
    <div class="modal" style="width: min(480px, 100%);">
      <div class="modal-header">
        <div class="row">
          <Icon name="shield" size={17} />
          <h2 id="dc-pair-title">Confirm device pairing</h2>
        </div>
        <button class="btn btn-ghost btn-sm" disabled={busy} onclick={() => decidePair(false)} aria-label="Reject pairing">
          <Icon name="x" size={15} />
        </button>
      </div>
      <div class="modal-body">
        <p style="margin: 0; color: var(--text-secondary);">
          <strong style="color: var(--text-primary);">{pairingRequest.peer_device_name}</strong> ({pairingRequest.peer_device_type}) wants to pair with this device.
        </p>
        <div style="padding: 14px 16px; border: 1px solid var(--border); border-radius: var(--radius-md); background: var(--bg-subtle); text-align: center;">
          <div class="muted" style="font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em;">Verification Code</div>
          <div class="mono" style="font-size: 28px; font-weight: 700; letter-spacing: 0.18em; margin: 6px 0;">
            {pairingRequest.sas_code.slice(0, 3)} {pairingRequest.sas_code.slice(3)}
          </div>
          <div class="muted" style="font-size: 11.5px;">
            ID: <span class="mono">{pairingRequest.peer_device_id}</span> · Key: <span class="mono">{pairingRequest.peer_fingerprint}</span>
          </div>
        </div>
        <p class="muted" style="margin: 0;">
          Only accept if this 6-digit code matches the code shown on the other device.
        </p>
        {#if errorMsg}
          <div class="notice notice-err" style="font-size: 12px;">{errorMsg}</div>
        {/if}
      </div>
      <div class="modal-footer">
        <button class="btn" disabled={busy} onclick={() => decidePair(false)}>Reject</button>
        <button class="btn btn-primary" disabled={busy} onclick={() => decidePair(true)}>Accept &amp; Pair</button>
      </div>
    </div>
  </div>
{:else if incomingTransfer && incomingTransfer.status === 'awaiting_approval'}
  <div class="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="dc-tx-title" use:dialogFocusTrap={{ onClose: onDismissTransfer }}>
    <div class="modal" style="width: min(560px, 100%);">
      <div class="modal-header">
        <div class="row">
          <Icon name="devices" size={17} />
          <h2 id="dc-tx-title">Incoming download queue</h2>
        </div>
        <button class="btn btn-ghost btn-sm" onclick={onDismissTransfer} aria-label="Dismiss for now">
          <Icon name="x" size={15} />
        </button>
      </div>
      <div class="modal-body">
        <div class="row-wrap" style="justify-content: space-between; padding: 10px 12px; border: 1px solid var(--border); border-radius: var(--radius-md); background: var(--bg-subtle);">
          <div>
            <div class="muted" style="font-size: 11px;">Sender</div>
            <div style="font-weight: 600;">{incomingTransfer.peer_device_name}</div>
          </div>
          <span class="badge badge-accent">{incomingTransfer.item_count} item{incomingTransfer.item_count === 1 ? '' : 's'}</span>
        </div>

        <p class="muted" style="margin: 0; line-height: 1.5;">
          Every link will be re-validated and routed locally by Intense Media Downloader before joining the download queue.
        </p>

        {#if reviewingQueue}
          <div style="max-height: 260px; overflow-y: auto; border: 1px solid var(--border); border-radius: var(--radius-md); background: var(--bg-canvas);">
            {#each incomingTransfer.items as it, idx (it.item_id || idx)}
              <div style="padding: 9px 12px; border-bottom: {idx < incomingTransfer.items.length - 1 ? '1px solid var(--border)' : 'none'}; font-size: 12px;">
                <div style="font-weight: 600; color: var(--text-primary);">{it.title || it.url}</div>
                <div class="muted mono" style="word-break: break-all; font-size: 11px; margin-top: 2px;">{it.url}</div>
                <div class="muted" style="font-size: 11px; margin-top: 2px;">Mode: {it.mode}{#if it.output_format} · Format: {it.output_format.toUpperCase()}{/if}</div>
              </div>
            {/each}
          </div>
        {/if}

        {#if errorMsg}
          <div class="notice notice-err" style="font-size: 12px;">{errorMsg}</div>
        {/if}
      </div>
      <div class="modal-footer" style="justify-content: space-between;">
        <button class="btn btn-ghost" onclick={() => (reviewingQueue = !reviewingQueue)}>
          {reviewingQueue ? 'Hide Queue' : 'Review Queue'}
        </button>
        <div class="row">
          <button class="btn" disabled={busy} onclick={rejectTx}>Reject</button>
          <button class="btn btn-primary" disabled={busy} onclick={acceptTx}>
            {busy ? 'Queueing…' : 'Accept'}
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}
