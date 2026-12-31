<script lang="ts">
  import Icon from './Icon.svelte';
  import { dialogFocusTrap } from '../lib/a11y';
  import type { DeviceConnectStatus, TransferQueueItem } from '../lib/types';

  interface Props {
    open: boolean;
    items: TransferQueueItem[];
    sourceLabel: string;
    dcStatus: DeviceConnectStatus | null;
    onClose: () => void;
    onSend: (deviceId: string, items: TransferQueueItem[]) => Promise<void>;
    onOpenSettings: () => void;
  }

  let { open, items, sourceLabel, dcStatus, onClose, onSend, onOpenSettings }: Props = $props();

  let sendingTo = $state<string | null>(null);
  let errorMsg = $state('');
  let sentMsg = $state('');

  function deviceTypeLabel(t: string): string {
    if (t === 'windows') return 'Windows';
    if (t === 'android') return 'Android';
    if (t === 'android-playstore') return 'Android (Play Store)';
    if (t === 'macos') return 'macOS';
    if (t === 'linux') return 'Linux';
    return t || 'Device';
  }

  async function handleSend(deviceId: string, name: string) {
    errorMsg = '';
    sentMsg = '';
    sendingTo = deviceId;
    try {
      await onSend(deviceId, items);
      sentMsg = `Sent ${items.length} item(s) to ${name}. Waiting for approval on that device.`;
      setTimeout(() => {
        if (open) onClose();
      }, 1200);
    } catch (e) {
      errorMsg = String(e);
    } finally {
      sendingTo = null;
    }
  }
</script>

{#if open}
  <div class="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="send-dc-title" use:dialogFocusTrap={{ onClose }}>
    <div class="modal" style="width: min(520px, 100%);">
      <div class="modal-header">
        <div>
          <div class="row">
            <Icon name="devices" size={17} />
            <h2 id="send-dc-title">Send download queue to device</h2>
          </div>
          <p class="muted" style="margin: 2px 0 0;">
            {items.length} item(s) from {sourceLabel} · Encrypted local Wi-Fi transfer
          </p>
        </div>
        <button class="btn btn-ghost btn-sm" onclick={onClose} aria-label="Close">
          <Icon name="x" size={15} />
        </button>
      </div>

      <div class="modal-body">
        {#if !dcStatus?.running}
          <div class="notice notice-warn" style="align-items: center;">
            <Icon name="wifi" size={15} />
            <div style="flex: 1;">
              <strong>Device Connect is off.</strong> Enable it in Settings to pair devices and send download queues over your local Wi-Fi network.
            </div>
            <button class="btn btn-primary btn-sm" onclick={() => { onClose(); onOpenSettings(); }}>
              Open Settings
            </button>
          </div>
        {:else if dcStatus.paired_devices.length === 0}
          <div class="notice notice-info" style="align-items: center;">
            <Icon name="info" size={15} />
            <div style="flex: 1;">
              No paired devices yet. Pair a Windows PC or Android phone in <strong>Settings → Device Connect</strong>.
            </div>
            <button class="btn btn-primary btn-sm" onclick={() => { onClose(); onOpenSettings(); }}>
              Pair a Device
            </button>
          </div>
        {:else}
          <div style="display: flex; flex-direction: column; gap: 8px; max-height: 320px; overflow-y: auto;">
            {#each dcStatus.paired_devices as dev (dev.device_id)}
              <div
                style="display: flex; align-items: center; gap: 12px; padding: 10px 12px; border: 1px solid var(--border); border-radius: var(--radius-md); background: var(--bg-subtle);"
              >
                <div style="flex: 1; min-width: 0;">
                  <div style="font-weight: 600; display: flex; align-items: center; gap: 8px;">
                    <span style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">{dev.device_name}</span>
                    <span class="badge {dev.requires_repair ? 'badge-warn' : dev.online ? 'badge-ok' : ''}">
                      {dev.requires_repair ? 'Re-pair required' : dev.online ? 'Online' : 'Offline'}
                    </span>
                  </div>
                  <div class="muted" style="font-size: 12px; margin-top: 2px;">
                    {deviceTypeLabel(dev.device_type)} · <span class="mono">{dev.device_id}</span>
                  </div>
                  {#if dev.requires_repair}
                    <div style="font-size: 11px; color: var(--warn); margin-top: 3px;">
                      PIN changed. Re-pair this device in Settings → Device Connect.
                    </div>
                  {:else if !dev.online}
                    <div class="muted" style="font-size: 11px; margin-top: 3px;">
                      The IMD application must be open with Device Connect enabled to receive downloads.
                    </div>
                  {/if}
                </div>
                <button
                  class="btn btn-primary btn-sm"
                  disabled={!dev.online || dev.requires_repair || sendingTo !== null}
                  onclick={() => handleSend(dev.device_id, dev.device_name)}
                >
                  <Icon name="send" size={13} />
                  {sendingTo === dev.device_id ? 'Sending…' : 'Send'}
                </button>
              </div>
            {/each}
          </div>
        {/if}

        {#if errorMsg}
          <div class="notice notice-err" style="font-size: 12px;">{errorMsg}</div>
        {/if}
        {#if sentMsg}
          <div class="notice notice-ok" style="font-size: 12px;">{sentMsg}</div>
        {/if}
      </div>

      <div class="modal-footer">
        <button class="btn" onclick={onClose}>Close</button>
      </div>
    </div>
  </div>
{/if}
