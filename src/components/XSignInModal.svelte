<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import Icon from './Icon.svelte';
  import { api } from '../lib/api';
  import { dialogFocusTrap } from '../lib/a11y';
  import { isXCookieProfile } from '../lib/cookieProfile';
  import type { CookieProfile, SocialSessionVerificationResult } from '../lib/types';

  interface Props {
    open: boolean;
    onClose: () => void;
    onImported: (profile: CookieProfile) => void;
    onOpenBrowserImport: () => void;
  }

  let { open: isOpen, onClose, onImported, onOpenBrowserImport }: Props = $props();

  let busy = $state(false);
  let errorMsg = $state('');
  let statusMsg = $state('');
  let verifyUrl = $state('');
  let verifyResult = $state<SocialSessionVerificationResult | null>(null);
  let xProfiles = $state<CookieProfile[]>([]);

  async function refreshProfiles() {
    try {
      const all = await api.listCookieProfiles();
      xProfiles = all.filter((p) => isXCookieProfile(p));
    } catch {
      xProfiles = [];
    }
  }

  $effect(() => {
    if (isOpen) {
      errorMsg = '';
      statusMsg = '';
      verifyResult = null;
      refreshProfiles();
    }
  });

  async function openXInDefaultBrowser() {
    errorMsg = '';
    try {
      await api.openExternalUrl('https://x.com/i/flow/login');
      statusMsg =
        'Opened X sign-in in your default browser. After completing login (and any MFA/verification), export Netscape cookies.txt for x.com and click Import Session below.';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function importSessionFile() {
    errorMsg = '';
    statusMsg = '';
    const picked = await open({
      filters: [{ name: 'Netscape cookies.txt / JSON', extensions: ['txt', 'json'] }],
    });
    if (typeof picked !== 'string') return;
    busy = true;
    try {
      const prof = await api.importSocialCookieFile(picked, '', ['x']);
      await refreshProfiles();
      onImported(prof);
      statusMsg = `Imported "${prof.label}" (${prof.cookie_count} cookie(s), encrypted locally with OS protection). Click Verify Session to test.`;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }

  async function verifySession() {
    errorMsg = '';
    statusMsg = '';
    busy = true;
    try {
      const targetUrl = verifyUrl.trim() || 'https://x.com/NASA/status/1845678901234567890';
      const firstEnabled = xProfiles.find((p) => p.enabled !== false) ?? null;
      const res = await api.socialVerifySession(firstEnabled?.profile_id ?? null, targetUrl);
      verifyResult = res;
      await refreshProfiles();
      statusMsg = `${res.label}: ${res.message}`;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }
</script>

{#if isOpen}
  <div class="modal-backdrop" role="dialog" aria-modal="true" aria-label="Sign in to X" use:dialogFocusTrap={{ onClose }}>
    <div class="modal" style="max-width: 560px;">
      <div class="modal-header">
        <h2>Sign in to X (Browser Session)</h2>
        <button type="button" class="btn btn-ghost btn-sm" onclick={onClose} aria-label="Close"><Icon name="x" /></button>
      </div>
      <div class="modal-body">
        <div class="notice notice-info" style="font-size: 12.5px;">
          X blocks embedded WebView2 login popups with blank pages and redirect loops. Sign in safely using your own default browser instead — MFA, passkeys, and verification challenges work normally.
        </div>

        <ol style="margin: 0; padding-left: 20px; font-size: 12.5px; line-height: 1.6; color: var(--text-secondary);">
          <li>Click <strong>Open X in default browser</strong> and sign in to your X account.</li>
          <li>Export cookies for <code>x.com</code> in Netscape <code>cookies.txt</code> (or JSON) format using your browser extension, or use <strong>Import from browser</strong>.</li>
          <li>Click <strong>Import session</strong> below. Only X session cookies are stored, encrypted locally (DPAPI on Windows). Raw cookie values are never shown or logged.</li>
          <li>Click <strong>Verify session</strong> to check whether X accepts your enabled session profile(s).</li>
        </ol>

        <div class="row-wrap" style="gap: 8px;">
          <button type="button" class="btn btn-primary" onclick={openXInDefaultBrowser}>
            <Icon name="external" size={14} /> Open X in default browser
          </button>
          <button type="button" class="btn" disabled={busy} onclick={importSessionFile}>
            <Icon name="upload" size={14} /> Import session
          </button>
          <button type="button" class="btn" disabled={busy} onclick={() => { onClose(); onOpenBrowserImport(); }}>
            <Icon name="globe" size={14} /> Import from browser
          </button>
        </div>

        <div class="field" style="margin-top: 4px;">
          <span class="field-label">Optional X post URL to verify against</span>
          <div class="row" style="gap: 8px;">
            <input
              class="input"
              bind:value={verifyUrl}
              placeholder="https://x.com/user/status/..."
              aria-label="X post URL for verification"
            />
            <button type="button" class="btn" disabled={busy || xProfiles.length === 0} onclick={verifySession}>
              {busy ? 'Checking…' : 'Verify session'}
            </button>
          </div>
        </div>

        {#if xProfiles.length > 0}
          <div class="panel" style="padding: 10px 12px;">
            <div class="field-label" style="margin-bottom: 6px;">Stored X cookie profiles ({xProfiles.length})</div>
            {#each xProfiles as p (p.profile_id)}
              <div class="row" style="justify-content: space-between; font-size: 12px; padding: 3px 0;">
                <span>
                  <strong>{p.label}</strong>
                  <span class="muted"> · {p.cookie_count} cookies · {p.enabled === false ? 'disabled' : 'enabled'}</span>
                </span>
                <span class="badge {p.status === 'working' || p.status === 'valid' ? 'badge-ok' : 'badge-warn'}">{p.status}</span>
              </div>
            {/each}
          </div>
        {:else}
          <div class="muted" style="font-size: 12px;">No X cookie profiles imported yet.</div>
        {/if}

        {#if errorMsg}
          <div class="notice notice-err" style="font-size: 12px;">{errorMsg}</div>
        {/if}
        {#if verifyResult}
          <div class="notice {verifyResult.status === 'session_accepted' ? 'notice-ok' : verifyResult.status === 'session_available' ? 'notice-info' : 'notice-warn'}" style="font-size: 12px;">
            <div><strong>{verifyResult.label}:</strong> {verifyResult.message}</div>
          </div>
        {:else if statusMsg}
          <div class="notice notice-ok" style="font-size: 12px;">{statusMsg}</div>
        {/if}
      </div>
      <div class="modal-footer">
        <button type="button" class="btn" onclick={onClose}>Close</button>
      </div>
    </div>
  </div>
{/if}
