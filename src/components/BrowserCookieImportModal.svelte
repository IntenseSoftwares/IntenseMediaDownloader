<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from './Icon.svelte';
  import { dialogFocusTrap } from '../lib/a11y';
  import { api } from '../lib/api';
  import { CHROME_ABE_BLOG_URL } from '../lib/cookieProfile';
  import type {
    BrowserImportError,
    BrowserKind,
    BrowserProfileInfo,
    CookieProfile,
    SocialScope,
  } from '../lib/types';

  interface Props {
    initialScopes?: SocialScope[];
    onImported: (profile: CookieProfile) => void;
    onFallbackToNetscape?: () => void;
    onClose: () => void;
  }

  let {
    initialScopes = ['instagram'],
    onImported,
    onFallbackToNetscape,
    onClose,
  }: Props = $props();

  const BROWSER_ORDER: BrowserKind[] = ['chrome', 'edge', 'brave', 'firefox'];

  let loading = $state(true);
  let checkingRunning = $state(false);
  let importing = $state(false);
  let profiles = $state<BrowserProfileInfo[]>([]);
  let selectedBrowser = $state<BrowserKind | null>(null);
  let selectedProfileId = $state<string>('');
  let selectedScopes = $state<SocialScope[]>(['instagram']);
  let profileLabel = $state('');
  let consentChecked = $state(false); // Never pre-checked!
  let runningStatusMsg = $state('');
  let browserRunning = $state(false);
  let importError = $state<BrowserImportError | null>(null);
  let generalError = $state('');

  const groupedBrowsers = $derived.by(() => {
    const map = new Map<BrowserKind, { label: string; items: BrowserProfileInfo[] }>();
    for (const b of BROWSER_ORDER) {
      const items = profiles.filter((p) => p.browser === b);
      if (items.length > 0) {
        map.set(b, { label: items[0].browser_label, items });
      }
    }
    return Array.from(map.entries()).map(([browser, val]) => ({
      browser,
      label: val.label,
      items: val.items,
    }));
  });

  const selectedProfile = $derived(
    profiles.find((p) => p.browser === selectedBrowser && p.profile_id === selectedProfileId) ?? null,
  );

  onMount(() => {
    selectedScopes = initialScopes.length > 0 ? [...initialScopes] : ['instagram'];
    loadProfiles();
  });

  async function loadProfiles() {
    loading = true;
    generalError = '';
    importError = null;
    try {
      const found = await api.browserCookieListProfiles();
      profiles = found;
      if (found.length > 0) {
        const keep = found.find(
          (p) => p.browser === selectedBrowser && p.profile_id === selectedProfileId,
        );
        const pick = keep ?? found[0];
        selectedBrowser = pick.browser;
        selectedProfileId = pick.profile_id;
        browserRunning = pick.running;
        runningStatusMsg = pick.running
          ? `${pick.browser_label} is currently running. Close every window completely (including background processes) before importing, then click Check Again.`
          : '';
        if (!profileLabel.trim()) {
          suggestLabel(pick);
        }
      } else {
        selectedBrowser = null;
        selectedProfileId = '';
        browserRunning = false;
        runningStatusMsg = '';
      }
    } catch (e) {
      generalError = `Could not inspect local browser locations: ${e}`;
    } finally {
      loading = false;
    }
  }

  function suggestLabel(p: BrowserProfileInfo) {
    const scopeName = selectedScopes.length === 1
      ? selectedScopes[0].charAt(0).toUpperCase() + selectedScopes[0].slice(1)
      : 'Social';
    profileLabel = `${scopeName} - ${p.browser_label} (${p.display_name})`;
  }

  function selectProfile(p: BrowserProfileInfo) {
    selectedBrowser = p.browser;
    selectedProfileId = p.profile_id;
    browserRunning = p.running;
    importError = null;
    generalError = '';
    runningStatusMsg = p.running
      ? `${p.browser_label} is currently running. Close every window completely (including background processes) before importing, then click Check Again.`
      : '';
    suggestLabel(p);
  }

  function toggleScope(scope: SocialScope) {
    if (selectedScopes.includes(scope)) {
      selectedScopes = selectedScopes.filter((s) => s !== scope);
    } else {
      selectedScopes = [...selectedScopes, scope];
    }
    if (selectedProfile) {
      suggestLabel(selectedProfile);
    }
  }

  async function checkRunningAgain() {
    if (!selectedBrowser) return;
    checkingRunning = true;
    importError = null;
    generalError = '';
    try {
      const st = await api.browserCookieCheckRunning(selectedBrowser);
      browserRunning = st.running;
      runningStatusMsg = st.message;
      profiles = profiles.map((p) =>
        p.browser === selectedBrowser ? { ...p, running: st.running } : p,
      );
    } catch (e) {
      generalError = `Could not check browser state: ${e}`;
    } finally {
      checkingRunning = false;
    }
  }

  async function runImport() {
    if (!selectedProfile || !consentChecked || selectedScopes.length === 0) return;
    importing = true;
    importError = null;
    generalError = '';
    try {
      const res = await api.importSocialBrowserCookies(
        selectedProfile.browser,
        selectedProfile.profile_id,
        selectedScopes,
        consentChecked,
        profileLabel.trim(),
      );
      if (res.ok && res.profile) {
        onImported(res.profile);
      } else if (res.error) {
        importError = res.error;
        if (res.error.code === 'browser_running') {
          browserRunning = true;
          runningStatusMsg = res.error.message;
        }
      } else {
        generalError = 'Browser cookie import did not return a profile.';
      }
    } catch (e) {
      generalError = `Browser cookie import failed: ${e}`;
    } finally {
      importing = false;
    }
  }

  function openExternal(url: string) {
    api.openExternalUrl(url).catch(() => {});
  }
</script>

<div class="modal-backdrop" role="dialog" aria-modal="true" aria-label="Import from Browser" use:dialogFocusTrap={{ onClose }}>
  <div class="modal" style="width: min(640px, 100%); max-height: 90vh; display: flex; flex-direction: column;">
    <div class="modal-header">
      <h2 style="display: flex; align-items: center; gap: 8px;">
        <Icon name="globe" size={16} /> Import from Browser
      </h2>
      <button class="btn btn-ghost btn-sm" onclick={onClose} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>

    <div class="modal-body" style="overflow-y: auto; display: flex; flex-direction: column; gap: 12px;">
      <p class="muted" style="margin: 0; font-size: 12.5px; line-height: 1.5;">
        IMD can import supported social-site cookies directly from your local browser profile. For some browsers, you must close every browser window completely before importing.
      </p>

      {#if generalError}
        <div class="notice notice-err" style="font-size: 12.5px;">{generalError}</div>
      {/if}

      {#if loading}
        <div class="muted">Detecting installed browsers and profiles…</div>
      {:else if groupedBrowsers.length === 0}
        <div class="notice notice-warn" style="display: flex; flex-direction: column; gap: 6px;">
          <strong>No supported browser profiles were detected.</strong>
          <div style="font-size: 12.5px;">
            IMD checked standard profile locations for Google Chrome, Microsoft Edge, Brave, and Firefox. Use <strong>Method 1 — Export Netscape cookies.txt</strong> instead.
          </div>
          {#if onFallbackToNetscape}
            <div>
              <button class="btn btn-primary btn-sm" onclick={onFallbackToNetscape}>
                Use Import Netscape cookies.txt
              </button>
            </div>
          {/if}
        </div>
      {:else}
        <!-- Detected browsers & profiles -->
        <div>
          <div class="field-label" style="margin-bottom: 6px;">1. Choose a detected browser and profile</div>
          <div style="display: flex; flex-direction: column; gap: 8px;">
            {#each groupedBrowsers as grp (grp.browser)}
              <div style="border: 1px solid var(--border); border-radius: var(--radius-md); padding: 8px 10px; background: var(--bg-subtle);">
                <div class="row" style="justify-content: space-between; margin-bottom: 6px;">
                  <strong style="font-size: 12.5px;">{grp.label}</strong>
                  {#if grp.items[0]?.running}
                    <span class="badge badge-warn">Running — close to import</span>
                  {:else}
                    <span class="badge badge-ok">Closed</span>
                  {/if}
                </div>
                <div style="display: flex; flex-wrap: wrap; gap: 6px;">
                  {#each grp.items as p (`${p.browser}:${p.profile_id}`)}
                    <button
                      type="button"
                      class="btn btn-sm"
                      style="border-color: {selectedBrowser === p.browser && selectedProfileId === p.profile_id ? 'var(--accent)' : 'var(--border)'}; background: {selectedBrowser === p.browser && selectedProfileId === p.profile_id ? 'var(--accent-soft)' : 'var(--bg-surface)'};"
                      onclick={() => selectProfile(p)}
                    >
                      {p.display_name}
                    </button>
                  {/each}
                </div>
              </div>
            {/each}
          </div>
          {#if selectedProfile?.encryption_note}
            <div class="muted" style="font-size: 11.5px; margin-top: 6px; line-height: 1.45;">
              {selectedProfile.encryption_note}
            </div>
          {/if}
        </div>

        <!-- Running browser warning -->
        {#if browserRunning && selectedProfile}
          <div class="notice notice-warn" style="display: flex; flex-direction: column; gap: 8px;">
            <div style="font-weight: 600; font-size: 12.5px;">
              Close {selectedProfile.browser_label} completely before importing
            </div>
            <div style="font-size: 12px; line-height: 1.45;">
              {runningStatusMsg || `${selectedProfile.browser_label} is still running. Background processes may keep the cookie database locked. IMD will never close your browser automatically.`}
            </div>
            <div class="row" style="gap: 8px;">
              <button class="btn btn-sm" disabled={checkingRunning} onclick={checkRunningAgain}>
                <Icon name="refresh" size={13} /> {checkingRunning ? 'Checking…' : 'Check Again'}
              </button>
              {#if onFallbackToNetscape}
                <button class="btn btn-ghost btn-sm" onclick={onFallbackToNetscape}>
                  Export cookies.txt instead
                </button>
              {/if}
            </div>
          </div>
        {:else if runningStatusMsg && selectedProfile && !browserRunning}
          <div class="notice notice-ok" style="font-size: 12px;">
            {runningStatusMsg}
          </div>
        {/if}

        <!-- Selected social platform scope -->
        <div>
          <div class="field-label" style="margin-bottom: 6px;">2. Select social platforms to import</div>
          <div class="row" style="gap: 14px; flex-wrap: wrap;">
            <label class="row" style="gap: 6px; font-size: 12.5px; cursor: pointer;">
              <input
                type="checkbox"
                checked={selectedScopes.includes('instagram')}
                onchange={() => toggleScope('instagram')}
              />
              Instagram <span class="muted mono" style="font-size: 11px;">(instagram.com, cdninstagram.com)</span>
            </label>
            <label class="row" style="gap: 6px; font-size: 12.5px; cursor: pointer;">
              <input
                type="checkbox"
                checked={selectedScopes.includes('facebook')}
                onchange={() => toggleScope('facebook')}
              />
              Facebook <span class="muted mono" style="font-size: 11px;">(facebook.com, fb.com, fb.watch, fbcdn.net)</span>
            </label>
            <label class="check-row">
              <input
                type="checkbox"
                checked={selectedScopes.includes('threads')}
                onchange={() => toggleScope('threads')}
              />
              Threads <span class="muted mono" style="font-size: 11px;">(threads.com, threads.net, instagram.com)</span>
            </label>
            <label class="check-row">
              <input
                type="checkbox"
                checked={selectedScopes.includes('x')}
                onchange={() => toggleScope('x')}
              />
              X <span class="muted mono" style="font-size: 11px;">(x.com, twitter.com)</span>
            </label>
            <label class="check-row">
              <input
                type="checkbox"
                checked={selectedScopes.includes('pixiv')}
                onchange={() => toggleScope('pixiv')}
              />
              Pixiv <span class="muted mono" style="font-size: 11px;">(pixiv.net)</span>
            </label>
          </div>
        </div>

        <!-- Profile label -->
        <div>
          <label class="field-label" for="browser-cookie-label">3. Profile label</label>
          <input
            id="browser-cookie-label"
            class="input"
            style="width: 100%; margin-top: 4px;"
            bind:value={profileLabel}
            placeholder="e.g. Instagram - Firefox"
          />
        </div>

        <!-- Permission disclosure dialog -->
        <div style="border: 1px solid var(--border-strong); border-radius: var(--radius-md); padding: 10px 12px; background: var(--bg-canvas); display: flex; flex-direction: column; gap: 8px;">
          <div class="row" style="gap: 6px; font-weight: 600; font-size: 12.5px;">
            <Icon name="shield" size={14} /> Permission Required Before Reading Browser Profile
          </div>
          <div style="display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 10px; font-size: 12px;">
            <div>
              <div style="font-weight: 600; color: var(--text-primary); margin-bottom: 3px;">IMD will access only:</div>
              <ul style="margin: 0; padding-left: 16px; color: var(--text-secondary); line-height: 1.45;">
                <li>Cookies belonging to Instagram.</li>
                <li>Cookies belonging to Facebook.</li>
                <li>Cookies belonging to Threads, X, or Pixiv (only when selected).</li>
              </ul>
            </div>
            <div>
              <div style="font-weight: 600; color: var(--text-primary); margin-bottom: 3px;">IMD will NOT access:</div>
              <ul style="margin: 0; padding-left: 16px; color: var(--text-secondary); line-height: 1.45;">
                <li>Saved passwords.</li>
                <li>Autofill information.</li>
                <li>Browsing history.</li>
                <li>Bookmarks.</li>
                <li>Other websites' cookies.</li>
                <li>Unrelated browser data.</li>
              </ul>
            </div>
          </div>

          <label class="row" style="gap: 8px; align-items: flex-start; font-size: 12.5px; padding-top: 4px; border-top: 1px solid var(--border); cursor: pointer;">
            <input type="checkbox" bind:checked={consentChecked} style="margin-top: 2px;" />
            <span>I authorize IMD to read the selected browser profile's cookies for the selected social platforms.</span>
          </label>
        </div>

        <!-- Structured error (especially Chrome 127+ App-Bound Encryption) -->
        {#if importError}
          <div class="notice notice-err" style="display: flex; flex-direction: column; gap: 8px;">
            <div style="font-weight: 600; font-size: 12.5px;">
              {#if importError.code === 'unsupported_browser_encryption'}
                Unsupported browser encryption
              {:else if importError.code === 'no_matching_cookies'}
                No matching social cookies found
              {:else if importError.code === 'browser_running'}
                Browser is still running
              {:else}
                Browser import could not complete
              {/if}
            </div>
            <div style="font-size: 12px; line-height: 1.45;">{importError.message}</div>
            <div class="row" style="gap: 8px; flex-wrap: wrap;">
              {#if importError.suggest_manual_export && onFallbackToNetscape}
                <button class="btn btn-primary btn-sm" onclick={onFallbackToNetscape}>
                  Use Method 1 — Import Netscape cookies.txt
                </button>
              {/if}
              {#if importError.code === 'unsupported_browser_encryption'}
                <button
                  class="btn btn-sm"
                  onclick={() => openExternal(importError?.reference_url || CHROME_ABE_BLOG_URL)}
                >
                  <Icon name="external" size={12} /> Learn More
                </button>
              {/if}
            </div>
          </div>
        {/if}
      {/if}
    </div>

    <div class="modal-footer">
      <button class="btn" onclick={onClose}>Cancel</button>
      <button class="btn btn-sm" disabled={loading || checkingRunning || !selectedBrowser} onclick={checkRunningAgain}>
        <Icon name="refresh" size={13} /> Check Again
      </button>
      <button
        class="btn btn-primary"
        disabled={
          loading ||
          importing ||
          !selectedProfile ||
          !consentChecked ||
          selectedScopes.length === 0 ||
          browserRunning
        }
        onclick={runImport}
      >
        {importing ? 'Importing…' : 'Authorize & Import'}
      </button>
    </div>
  </div>
</div>
