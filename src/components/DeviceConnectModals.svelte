<script lang="ts">
  import Icon from './Icon.svelte';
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
  <div class="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="dc-pair-title">
    <div class="modal" style="max-width: 460px;">
      <h3 id="dc-pair-title" class="section-title" style="display: flex; align-items: center; gap: 8px; margin-bottom: 6px;">
        <Icon name="shield" size={18} /> Confirm device pairing
      </h3>
      <p class="muted" style="margin: 0 0 12px;">
        <strong>{pairingRequest.peer_device_name}</strong> ({pairingRequest.peer_device_type}) wants to pair with this device.
      </p>
      <div style="padding: 12px; border: 1px solid var(--border); border-radius: 10px; background: var(--surface-2, var(--bg-soft)); text-align: center;">
        <div class="muted" style="font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em;">Verification Code</div>
        <div class="mono" style="font-size: 28px; font-weight: 700; letter-spacing: 0.18em; margin: 4px 0;">
          {pairingRequest.sas_code.slice(0, 3)} {pairingRequest.sas_code.slice(3)}
        </div>
        <div class="muted" style="font-size: 11px;">
          ID: <span class="mono">{pairingRequest.peer_device_id}</span> · Key: <span class="mono">{pairingRequest.peer_fingerprint}</span>
        </div>
      </div>
      <p class="muted" style="font-size: 12px; margin: 10px 0 0;">
        Only accept if this 6-digit code matches the code shown on the other device.
      </p>
      {#if errorMsg}
        <div class="banner banner-err" style="margin-top: 8px; font-size: 12px;">{errorMsg}</div>
      {/if}
      <div style="display: flex; justify-content: flex-end; gap: 8px; margin-top: 14px;">
        <button class="btn" disabled={busy} onclick={() => decidePair(false)}>Reject</button>
        <button class="btn btn-primary" disabled={busy} onclick={() => decidePair(true)}>Accept &amp; Pair</button>
      </div>
    </div>
  </div>
{:else if incomingTransfer && incomingTransfer.status === 'awaiting_approval'}
  <div class="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="dc-tx-title">
    <div class="modal" style="max-width: 560px;">
      <div class="section-head" style="margin-bottom: 10px;">
        <div>
          <h3 id="dc-tx-title" class="section-title" style="display: flex; align-items: center; gap: 8px;">
            <Icon name="devices" size={18} /> Incoming download queue
          </h3>
          <p class="muted" style="margin: 2px 0 0;">
            Sender: <strong>{incomingTransfer.peer_device_name}</strong> · Items: <strong>{incomingTransfer.item_count}</strong>
          </p>
        </div>
        <button class="btn btn-ghost btn-sm" onclick={onDismissTransfer} aria-label="Dismiss for now">
          <Icon name="x" size={15} />
        </button>
      </div>

      <p class="muted" style="font-size: 12px; margin: 0 0 10px;">
        Every link will be re-validated and routed locally by Intense Media Downloader before joining the download queue.
      </p>

      {#if reviewingQueue}
        <div style="max-height: 240px; overflow-y: auto; border: 1px solid var(--border); border-radius: 8px; padding: 8px; margin-bottom: 10px;">
          {#each incomingTransfer.items as it, idx (it.item_id || idx)}
            <div style="padding: 6px 4px; border-bottom: 1px solid var(--border); font-size: 12px;">
              <div style="font-weight: 600;">{it.title || it.url}</div>
              <div class="muted mono" style="word-break: break-all; font-size: 11px;">{it.url}</div>
              <div class="muted" style="font-size: 11px;">Mode: {it.mode}{#if it.output_format} · Format: {it.output_format.toUpperCase()}{/if}</div>
            </div>
          {/each}
        </div>
      {/if}

      {#if errorMsg}
        <div class="banner banner-err" style="margin-bottom: 10px; font-size: 12px;">{errorMsg}</div>
      {/if}

      <div style="display: flex; justify-content: flex-end; gap: 8px;">
        <button class="btn btn-ghost" onclick={() => (reviewingQueue = !reviewingQueue)}>
          {reviewingQueue ? 'Hide Queue' : 'Review Queue'}
        </button>
        <button class="btn" disabled={busy} onclick={rejectTx}>Reject</button>
        <button class="btn btn-primary" disabled={busy} onclick={acceptTx}>
          {busy ? 'Queueing…' : 'Accept'}
        </button>
      </div>
    </div>
  </div>
{/if}
