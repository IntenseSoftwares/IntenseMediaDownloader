<script lang="ts">
  import ConfirmDialog from './ConfirmDialog.svelte';
  import Icon from './Icon.svelte';
  import { api } from '../lib/api';
  import type { DeviceConnectStatus } from '../lib/types';

  interface Props {
    dcStatus: DeviceConnectStatus | null;
    defaultDeviceName: string;
    onStatusChange: (next: DeviceConnectStatus) => void;
    onReviewTransfer: (transferId: string) => void;
  }

  let { dcStatus, defaultDeviceName, onStatusChange, onReviewTransfer }: Props = $props();

  let setupName = $state('');
  let setupPin = $state('');
  let newPin = $state('');
  let pairDeviceId = $state('');
  let pairPin = $state('');
  let pairHost = $state('');
  let pairPort = $state('47831');
  let showManualHost = $state(false);
  let busy = $state(false);
  let msg = $state('');
  let msgKind = $state<'ok' | 'err' | 'info'>('info');
  let showAutoPairConfirm = $state(false);

  $effect(() => {
    if (!setupName && (dcStatus?.device_name || defaultDeviceName)) {
      setupName = dcStatus?.device_name || defaultDeviceName;
    }
  });

  function setMsg(text: string, kind: 'ok' | 'err' | 'info' = 'info') {
    msg = text;
    msgKind = kind;
  }

  function typeLabel(t: string): string {
    if (t === 'windows') return 'Windows';
    if (t === 'android') return 'Android';
    if (t === 'android-playstore') return 'Android (Play Store)';
    if (t === 'macos') return 'macOS';
    if (t === 'linux') return 'Linux';
    return t || 'Device';
  }

  async function enableDeviceConnect() {
    busy = true;
    setMsg('');
    try {
      const pinArg = setupPin.trim() ? setupPin.trim() : null;
      const next = await api.dcEnable(setupName.trim() || defaultDeviceName, pinArg, null);
      setupPin = '';
      onStatusChange(next);
      setMsg('Device Connect is now enabled on your local Wi-Fi network.', 'ok');
    } catch (e) {
      setMsg(String(e), 'err');
    } finally {
      busy = false;
    }
  }

  async function disableDeviceConnect() {
    busy = true;
    setMsg('');
    try {
      const next = await api.dcDisable();
      onStatusChange(next);
      setMsg('Device Connect disabled. Local listener and discovery stopped.', 'info');
    } catch (e) {
      setMsg(String(e), 'err');
    } finally {
      busy = false;
    }
  }

  async function saveDeviceName() {
    busy = true;
    setMsg('');
    try {
      const next = await api.dcUpdateName(setupName.trim());
      onStatusChange(next);
      setMsg('Device name updated.', 'ok');
    } catch (e) {
      setMsg(String(e), 'err');
    } finally {
      busy = false;
    }
  }

  async function updatePin() {
    if (!newPin.trim()) return;
    busy = true;
    setMsg('');
    try {
      const next = await api.dcChangePin(newPin.trim());
      newPin = '';
      onStatusChange(next);
      setMsg('PIN updated securely. Existing paired devices must re-pair.', 'ok');
    } catch (e) {
      setMsg(String(e), 'err');
    } finally {
      busy = false;
    }
  }

  function prefillDiscovered(id: string, host: string, port: number) {
    pairDeviceId = id;
    pairHost = host;
    pairPort = String(port);
    showManualHost = false;
    setMsg(`Selected ${id}. Enter its PIN to connect.`, 'info');
  }

  async function connectToDevice() {
    busy = true;
    setMsg('');
    try {
      const portNum = pairHost.trim() ? Number(pairPort) || 47831 : null;
      const paired = await api.dcPairDevice(
        pairDeviceId.trim(),
        pairPin.trim(),
        pairHost.trim() || null,
        portNum,
      );
      pairPin = '';
      const next = await api.dcGetStatus();
      onStatusChange(next);
      setMsg(`Paired with ${paired.device_name} (${paired.device_id}).`, 'ok');
    } catch (e) {
      setMsg(String(e), 'err');
    } finally {
      busy = false;
    }
  }

  async function respondPair(reqId: string, accept: boolean) {
    busy = true;
    try {
      await api.dcRespondPairing(reqId, accept);
      const next = await api.dcGetStatus();
      onStatusChange(next);
    } catch (e) {
      setMsg(String(e), 'err');
    } finally {
      busy = false;
    }
  }

  async function pingDevice(id: string, name: string) {
    busy = true;
    try {
      const ok = await api.dcPingDevice(id);
      const next = await api.dcGetStatus();
      onStatusChange(next);
      setMsg(
        ok
          ? `${name} is online and ready.`
          : `${name} is offline. Open IMD on that device with Device Connect enabled.`,
        ok ? 'ok' : 'info',
      );
    } catch (e) {
      setMsg(String(e), 'err');
    } finally {
      busy = false;
    }
  }

  async function removeDevice(id: string, name: string) {
    busy = true;
    try {
      await api.dcRemoveDevice(id);
      const next = await api.dcGetStatus();
      onStatusChange(next);
      setMsg(`Removed paired device ${name} and invalidated its trust credentials.`, 'info');
    } catch (e) {
      setMsg(String(e), 'err');
    } finally {
      busy = false;
    }
  }

  async function refreshStatus() {
    const next = await api.dcGetStatus();
    onStatusChange(next);
  }

  async function toggleAutoAcceptPairing(nextVal: boolean) {
    if (nextVal) {
      showAutoPairConfirm = true;
      return;
    }
    busy = true;
    setMsg('');
    try {
      const next = await api.dcSetAutoAcceptPairing(false);
      onStatusChange(next);
      setMsg('Automatic pairing acceptance disabled. Manual 6-digit confirmation restored.', 'info');
    } catch (e) {
      setMsg(String(e), 'err');
    } finally {
      busy = false;
    }
  }

  async function confirmEnableAutoAcceptPairing() {
    showAutoPairConfirm = false;
    busy = true;
    setMsg('');
    try {
      const next = await api.dcSetAutoAcceptPairing(true);
      onStatusChange(next);
      setMsg('Automatic pairing acceptance enabled for valid PIN handshakes.', 'ok');
    } catch (e) {
      setMsg(String(e), 'err');
    } finally {
      busy = false;
    }
  }

  async function toggleDeviceAutoAccept(deviceId: string, deviceName: string, enabled: boolean) {
    busy = true;
    setMsg('');
    try {
      const next = await api.dcSetDeviceAutoAcceptDownloads(deviceId, enabled);
      onStatusChange(next);
      setMsg(
        enabled
          ? `Automatic incoming download queues enabled for ${deviceName}.`
          : `Automatic incoming download queues disabled for ${deviceName}.`,
        'info',
      );
    } catch (e) {
      setMsg(String(e), 'err');
    } finally {
      busy = false;
    }
  }

  async function copyDeviceId() {
    if (!dcStatus?.device_id) return;
    await api.writeClipboardText(dcStatus.device_id);
    setMsg(`Copied Device ID ${dcStatus.device_id}.`, 'ok');
  }

  async function clearHistory() {
    await api.dcClearTransferHistory();
    await refreshStatus();
    setMsg('Transfer history cleared.', 'info');
  }

  function statusLabel(s: string): string {
    switch (s) {
      case 'sending': return 'Sending';
      case 'received': return 'Received';
      case 'awaiting_approval': return 'Awaiting approval';
      case 'accepted': return 'Accepted';
      case 'rejected': return 'Rejected';
      case 'device_disconnected': return 'Device disconnected';
      default: return 'Failed';
    }
  }
</script>

<div class="panel">
  <div class="section-head">
    <div>
      <h3 class="section-title" style="display: flex; align-items: center; gap: 8px;">
        <Icon name="devices" size={18} /> Device Connect (Local Wi-Fi)
        <span class="badge {dcStatus?.running ? 'badge-ok' : ''}">
          {dcStatus?.running ? 'Active' : 'Off'}
        </span>
      </h3>
      <p class="muted" style="margin: 2px 0 0;">
        Exchange download queues directly between Windows and Android devices on the same Wi-Fi network.
        No cloud account or external server is used. <strong>Off by default.</strong>
      </p>
    </div>
    <button class="btn btn-sm" onclick={refreshStatus} disabled={busy}>
      <Icon name="refresh" size={13} /> Refresh
    </button>
  </div>

  <div class="notice notice-info" style="margin-bottom: 12px; font-size: 12px;">
    <Icon name="info" size={15} />
    <div>
      <strong>Important:</strong> Both devices must have Intense Media Downloader open with Device Connect enabled on the same local Wi-Fi network.
      Closed apps cannot receive downloads.
    </div>
  </div>

  {#if msg}
    <div class="notice {msgKind === 'err' ? 'notice-err' : msgKind === 'ok' ? 'notice-ok' : 'notice-info'}" style="margin-bottom: 12px; font-size: 12px;">
      {msg}
    </div>
  {/if}

  <div class="setting-row">
    <div class="setting-meta">
      <div class="name">This Device ID</div>
      <div class="desc">Unique cryptographic identity (never derived from your device name). Key fingerprint: <span class="mono">{dcStatus?.fingerprint || '—'}</span></div>
    </div>
    <div class="setting-ctrl" style="gap: 8px;">
      <span class="mono" style="font-weight: 600;">{dcStatus?.device_id || 'Initializing…'}</span>
      <button class="btn btn-sm" onclick={copyDeviceId} disabled={!dcStatus?.device_id}>
        <Icon name="copy" size={13} /> Copy
      </button>
    </div>
  </div>

  <div class="setting-row">
    <div class="setting-meta">
      <div class="name">Device Name</div>
      <div class="desc">Friendly label shown to nearby devices during discovery and transfers.</div>
    </div>
    <div class="setting-ctrl" style="width: 300px; gap: 8px;">
      <input class="input" type="text" maxlength="48" bind:value={setupName} placeholder="Parijat's Desktop" />
      {#if dcStatus?.running}
        <button class="btn btn-sm" onclick={saveDeviceName} disabled={busy}>Save</button>
      {/if}
    </div>
  </div>

  {#if !dcStatus?.running}
    {#if !dcStatus?.pin_configured}
      <div class="setting-row">
        <div class="setting-meta">
          <div class="name">Device PIN (6–12 digits)</div>
          <div class="desc">Required once before enabling. Stored only as an Argon2id hash — never broadcast or logged.</div>
        </div>
        <div class="setting-ctrl" style="width: 240px;">
          <input class="input mono" type="password" inputmode="numeric" maxlength="12" bind:value={setupPin} placeholder="e.g. 482916" />
        </div>
      </div>
    {/if}
    <div class="setting-row">
      <div class="setting-meta">
        <div class="name">Enable Device Connect</div>
        <div class="desc">Starts encrypted local-network listener and mDNS discovery on your private Wi-Fi.</div>
      </div>
      <div class="setting-ctrl">
        <button class="btn btn-primary" onclick={enableDeviceConnect} disabled={busy || (!dcStatus?.pin_configured && setupPin.trim().length < 6)}>
          <Icon name="wifi" size={14} /> {busy ? 'Starting…' : 'Enable Device Connect'}
        </button>
      </div>
    </div>
  {:else}
    <div class="setting-row">
      <div class="setting-meta">
        <div class="name">Device Connect is Active</div>
        <div class="desc">Listening on local port <span class="mono">{dcStatus.port}</span> with mDNS (<span class="mono">_imd-connect._tcp</span>) + LAN fallback.</div>
      </div>
      <div class="setting-ctrl">
        <button class="btn" onclick={disableDeviceConnect} disabled={busy}>Turn Off</button>
      </div>
    </div>

    <div class="setting-row">
      <div class="setting-meta">
        <div class="name">Change Device PIN</div>
        <div class="desc">Rotating the PIN invalidates existing trust and requires re-pairing connected devices.</div>
      </div>
      <div class="setting-ctrl" style="width: 300px; gap: 8px;">
        <input class="input mono" type="password" inputmode="numeric" maxlength="12" bind:value={newPin} placeholder="New 6–12 digit PIN" />
        <button class="btn btn-sm" onclick={updatePin} disabled={busy || newPin.trim().length < 6}>Update PIN</button>
      </div>
    </div>
  {/if}

  <div class="setting-row">
    <div class="setting-meta">
      <div class="name">Automatically accept incoming pairing requests</div>
      <div class="desc">
        Off by default. When enabled, incoming requests that pass PIN cryptographic verification, identity signature checks, replay protection, rate limiting, and local-network checks pair without manual confirmation.
      </div>
    </div>
    <div class="setting-ctrl" style="width: auto;">
      <label class="check-row">
        <input
          type="checkbox"
          checked={dcStatus?.auto_accept_pairing ?? false}
          disabled={busy}
          onchange={(e) => {
            const target = e.currentTarget as HTMLInputElement;
            const want = target.checked;
            if (want) {
              target.checked = false;
            }
            toggleAutoAcceptPairing(want);
          }}
        />
        <span>{dcStatus?.auto_accept_pairing ? 'Enabled' : 'Off'}</span>
      </label>
    </div>
  </div>
</div>

{#if showAutoPairConfirm}
  <ConfirmDialog
    title="Enable automatic pairing?"
    message="Devices with a valid Device Connect PIN can pair automatically without manual confirmation on this device. Only enable this on networks and devices you trust."
    detail="PIN verification, Ed25519 identity signature checks, replay protection, rate limiting, protocol validation, and local-network restrictions remain active."
    confirmLabel="Enable Auto-Accept"
    onConfirm={confirmEnableAutoAcceptPairing}
    onCancel={() => (showAutoPairConfirm = false)}
  />
{/if}

{#if dcStatus?.running}
  {#if dcStatus.pending_pairings.length > 0}
    <div class="panel">
      <h3 class="section-title">Pending Pairing Requests</h3>
      {#each dcStatus.pending_pairings as req (req.request_id)}
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name">{req.peer_device_name} ({typeLabel(req.peer_device_type)})</div>
            <div class="desc">
              <span class="mono">{req.peer_device_id}</span> · Code: <strong class="mono">{req.sas_code.slice(0, 3)} {req.sas_code.slice(3)}</strong>
              {#if req.message} — {req.message}{/if}
            </div>
          </div>
          <div class="setting-ctrl" style="gap: 6px;">
            {#if req.direction === 'incoming'}
              <button class="btn btn-sm" onclick={() => respondPair(req.request_id, false)} disabled={busy}>Reject</button>
              <button class="btn btn-primary btn-sm" onclick={() => respondPair(req.request_id, true)} disabled={busy}>Accept</button>
            {:else}
              <span class="badge badge-warn">Waiting on peer…</span>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  {/if}

  <div class="panel">
    <h3 class="section-title">Discoverable Devices on Local Wi-Fi</h3>
    {#if dcStatus.discovered_devices.length === 0}
      <p class="muted" style="margin: 6px 0 0;">
        No other IMD devices discovered yet. Open IMD on another Windows PC or Android device with Device Connect enabled on the same Wi-Fi.
      </p>
    {:else}
      {#each dcStatus.discovered_devices as dev (dev.device_id)}
        <div class="setting-row">
          <div class="setting-meta">
            <div class="name" style="display: flex; align-items: center; gap: 8px;">
              {dev.device_name}
              <span class="badge {dev.paired ? 'badge-ok' : ''}">{dev.paired ? 'Paired' : dev.online ? 'Available' : 'Offline'}</span>
            </div>
            <div class="desc">
              {typeLabel(dev.device_type)} · <span class="mono">{dev.device_id}</span> · <span class="mono">{dev.host}:{dev.port}</span>
            </div>
          </div>
          <div class="setting-ctrl">
            {#if !dev.paired}
              <button class="btn btn-primary btn-sm" onclick={() => prefillDiscovered(dev.device_id, dev.host, dev.port)}>Select to Pair</button>
            {/if}
          </div>
        </div>
      {/each}
    {/if}
  </div>

  <div class="panel">
    <div class="section-head">
      <div>
        <h3 class="section-title">Connect to Device</h3>
        <p class="muted" style="margin: 2px 0 0;">Enter the target device’s ID and PIN. Both devices must confirm the matching 6-digit verification code.</p>
      </div>
      <button class="btn btn-ghost btn-sm" onclick={() => (showManualHost = !showManualHost)}>
        {showManualHost ? 'Hide IP/Port' : 'Manual IP/Port'}
      </button>
    </div>
    <div style="display: grid; grid-template-columns: 1fr 180px auto; gap: 10px; align-items: end;">
      <div>
        <label class="muted" style="font-size: 11px; display: block; margin-bottom: 4px;" for="dc-pair-id">Device ID</label>
        <input id="dc-pair-id" class="input mono" type="text" bind:value={pairDeviceId} placeholder="IMD-ANDROID-A8F32C" />
      </div>
      <div>
        <label class="muted" style="font-size: 11px; display: block; margin-bottom: 4px;" for="dc-pair-pin">PIN</label>
        <input id="dc-pair-pin" class="input mono" type="password" inputmode="numeric" maxlength="12" bind:value={pairPin} placeholder="••••••" />
      </div>
      <button class="btn btn-primary" onclick={connectToDevice} disabled={busy || !pairDeviceId.trim() || pairPin.trim().length < 6}>
        Connect
      </button>
    </div>
    {#if showManualHost}
      <div style="display: grid; grid-template-columns: 1fr 140px; gap: 10px; margin-top: 10px;">
        <div>
          <label class="muted" style="font-size: 11px; display: block; margin-bottom: 4px;" for="dc-pair-host">Local IP Address (optional)</label>
          <input id="dc-pair-host" class="input mono" type="text" bind:value={pairHost} placeholder="192.168.1.42" />
        </div>
        <div>
          <label class="muted" style="font-size: 11px; display: block; margin-bottom: 4px;" for="dc-pair-port">Port</label>
          <input id="dc-pair-port" class="input mono" type="text" bind:value={pairPort} placeholder="47831" />
        </div>
      </div>
    {/if}
  </div>
{/if}

<div class="panel">
  <h3 class="section-title">Paired Devices</h3>
  {#if !dcStatus || dcStatus.paired_devices.length === 0}
    <p class="muted" style="margin: 6px 0 0;">No paired devices saved.</p>
  {:else}
    {#each dcStatus.paired_devices as dev (dev.device_id)}
      <div class="setting-row">
        <div class="setting-meta">
          <div class="name" style="display: flex; align-items: center; gap: 8px;">
            {dev.device_name}
            <span class="badge {dev.requires_repair ? 'badge-warn' : dev.online ? 'badge-ok' : ''}">
              {dev.requires_repair ? 'Re-pair required' : dev.online ? 'Online' : 'Offline'}
            </span>
          </div>
          <div class="desc">
            {typeLabel(dev.device_type)} · <span class="mono">{dev.device_id}</span>
            {#if dev.last_connected_at} · Last connected: {new Date(dev.last_connected_at).toLocaleString()}{/if}
          </div>
          {#if !dev.online && !dev.requires_repair}
            <div class="muted" style="font-size: 11px; margin-top: 2px;">The IMD application must be open to receive downloads.</div>
          {/if}
          {#if !dev.requires_repair}
            <label class="check-row" style="margin-top: 8px; font-size: 12px;">
              <input
                type="checkbox"
                checked={dev.auto_accept_downloads ?? false}
                disabled={busy}
                onchange={(e) => toggleDeviceAutoAccept(dev.device_id, dev.device_name, (e.currentTarget as HTMLInputElement).checked)}
              />
              <span>Automatically accept incoming download requests from this device</span>
            </label>
          {/if}
        </div>
        <div class="setting-ctrl" style="gap: 6px;">
          {#if dcStatus?.running && !dev.requires_repair}
            <button class="btn btn-sm" onclick={() => pingDevice(dev.device_id, dev.device_name)} disabled={busy}>Check</button>
          {/if}
          <button class="btn btn-sm" onclick={() => removeDevice(dev.device_id, dev.device_name)} disabled={busy}>Remove</button>
        </div>
      </div>
    {/each}
  {/if}
</div>

<div class="panel">
  <div class="section-head">
    <h3 class="section-title">Transfer History</h3>
    <button class="btn btn-ghost btn-sm" onclick={clearHistory}>Clear History</button>
  </div>
  {#if (!dcStatus || (dcStatus.incoming_transfers.length === 0 && dcStatus.outgoing_transfers.length === 0))}
    <p class="muted" style="margin: 6px 0 0;">No queue transfers yet.</p>
  {:else}
    <div class="table-wrap">
      <table class="data-table">
        <thead><tr><th>Direction</th><th>Peer</th><th>Items</th><th>Status</th><th>Details</th></tr></thead>
        <tbody>
          {#each [...dcStatus.incoming_transfers, ...dcStatus.outgoing_transfers].sort((a, b) => b.updated_at.localeCompare(a.updated_at)).slice(0, 30) as tr (tr.transfer_id)}
            <tr>
              <td>{tr.direction === 'incoming' ? 'Received' : 'Sent'}</td>
              <td>{tr.peer_device_name}</td>
              <td class="mono">{tr.item_count}</td>
              <td>
                <span class="badge {tr.status === 'accepted' ? 'badge-ok' : tr.status === 'awaiting_approval' ? 'badge-warn' : tr.status === 'failed' || tr.status === 'rejected' ? 'badge-err' : ''}">
                  {statusLabel(tr.status)}
                </span>
              </td>
              <td>
                <span class="muted" style="font-size: 12px;">{tr.message || '—'}</span>
                {#if tr.direction === 'incoming' && tr.status === 'awaiting_approval'}
                  <button class="btn btn-primary btn-sm" style="margin-left: 8px;" onclick={() => onReviewTransfer(tr.transfer_id)}>Review</button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</div>
