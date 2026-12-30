<script lang="ts">
  import Icon from './Icon.svelte';
  import { api } from '../lib/api';
  import {
    CHROME_ABE_BLOG_URL,
    CHROME_COOKIE_EXTENSION_URL,
    FIREFOX_PROFILES_HELP_URL,
    INSTAGRAM_HOME_URL,
  } from '../lib/cookieProfile';

  interface Props {
    compact?: boolean;
    onImportNetscape?: () => void;
    onImportBrowser?: () => void;
    onOpenSettingsAuth?: () => void;
  }

  let {
    compact = false,
    onImportNetscape,
    onImportBrowser,
    onOpenSettingsAuth,
  }: Props = $props();

  function openLink(url: string) {
    api.openExternalUrl(url).catch(() => {});
  }
</script>

<div class="ig-tutorial" class:compact>
  <div class="ig-tutorial-head">
    <div style="display: flex; align-items: center; gap: 8px;">
      <Icon name="lock" size={16} />
      <h4 style="margin: 0; font-size: 14px;">How to import your Instagram session</h4>
    </div>
    <p class="muted" style="margin: 4px 0 0; font-size: 12.5px; line-height: 1.5;">
      IMD can use your existing Instagram browser session. <strong>You do not need to provide your Instagram password to IMD.</strong>
      Your cookies stay strictly local, encrypted at rest on Windows (DPAPI), and are never sent to Intense Softwares.
    </p>
  </div>

  <!-- Method 1 -->
  <section class="ig-method-card ig-method-recommended">
    <div class="row" style="justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px;">
      <div class="row" style="gap: 8px; align-items: center;">
        <h5 style="margin: 0; font-size: 13.5px;">Method 1 — Export cookies.txt (recommended)</h5>
        <span class="badge badge-ok">Recommended</span>
      </div>
      {#if onImportNetscape}
        <button class="btn btn-primary btn-sm" onclick={onImportNetscape}>
          <Icon name="upload" size={13} /> Import Netscape cookies.txt
        </button>
      {/if}
    </div>

    <ol class="ig-steps">
      <li>
        <strong>Step 1. Open Instagram in Chrome</strong>
        <div class="ig-step-body">
          Open
          <button class="link-btn" onclick={() => openLink(INSTAGRAM_HOME_URL)}>{INSTAGRAM_HOME_URL}</button>
          and sign in to your own Instagram account.
        </div>
      </li>

      <li>
        <strong>Step 2. Open the post</strong>
        <div class="ig-step-body">
          Open the exact Instagram Reel or post you want to download. Make sure it is accessible in the browser and complete any verification Instagram requests.
        </div>
      </li>

      <li>
        <strong>Step 3. Install the extension</strong>
        <div class="ig-step-body">
          Install <strong><code>Get cookies.txt LOCALLY</code></strong> from the Chrome Web Store:
          <div style="margin-top: 4px;">
            <button class="link-btn mono" style="word-break: break-all; text-align: left;" onclick={() => openLink(CHROME_COOKIE_EXTENSION_URL)}>
              {CHROME_COOKIE_EXTENSION_URL}
            </button>
          </div>
          <div class="muted" style="font-size: 11.5px; margin-top: 3px;">
            This is a third-party browser extension, <strong>not</strong> an Intense Softwares product.
          </div>
        </div>
      </li>

      <li>
        <strong>Step 4. Export the cookies</strong>
        <div class="ig-step-body">
          While the Instagram tab is active:
          <ol class="ig-substeps">
            <li>Click the extension icon.</li>
            <li>Make sure it is exporting cookies for <code>https://www.instagram.com/</code>.</li>
            <li>Find the <strong>Export Format</strong> dropdown.</li>
            <li>Select <strong>Netscape</strong>.</li>
            <li>Click <strong>Export</strong> and save the resulting <code>cookies.txt</code> file.</li>
          </ol>

          <!-- Clean visual reference diagram matching the extension's workflow -->
          <div class="ig-visual-ref" aria-label="Visual reference for exporting Netscape cookies.txt">
            <div class="ig-visual-ref-bar">
              <span class="ig-visual-ref-title">Get cookies.txt LOCALLY</span>
              <span class="badge" style="font-size: 10px;">Visual reference</span>
            </div>
            <div class="ig-visual-ref-site">
              <span class="muted" style="font-size: 11px;">Active site:</span>
              <code style="font-size: 11.5px;">https://www.instagram.com/</code>
            </div>
            <div class="ig-visual-ref-controls">
              <div class="ig-visual-ref-field">
                <span class="muted" style="font-size: 11px;">Export Format</span>
                <span class="ig-visual-ref-select">Netscape ▾</span>
              </div>
              <span class="ig-visual-ref-btn">Export</span>
            </div>
          </div>
        </div>
      </li>

      <li>
        <strong>Step 5. Import into IMD</strong>
        <div class="ig-step-body">
          Return to Intense Media Downloader, navigate to <strong>Settings → Social Media → Authentication</strong>, click <strong><code>Import Netscape cookies.txt</code></strong>, choose the exported file, and give the profile a sensible label such as <code>Instagram - Chrome</code>.
          {#if onOpenSettingsAuth}
            <button class="btn btn-ghost btn-sm" style="margin-left: 6px; padding: 2px 6px;" onclick={onOpenSettingsAuth}>
              Open Settings
            </button>
          {/if}
        </div>
      </li>

      <li>
        <strong>Step 6. Activate the session</strong>
        <div class="ig-step-body">
          Select the newly imported profile under <strong>Active Social Cookie Profile</strong>, enable <strong><code>Enable optional authenticated fallback</code></strong>, and click <strong>Save Settings</strong>.
        </div>
      </li>

      <li>
        <strong>Step 7. Retry the post</strong>
        <div class="ig-step-body">
          Return to <strong>Social Media</strong> and click <strong><code>Retry with Authorized Session</code></strong>. You never need to paste cookie values manually.
        </div>
      </li>
    </ol>
  </section>

  <!-- Method 2 -->
  <section class="ig-method-card">
    <div class="row" style="justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px;">
      <h5 style="margin: 0; font-size: 13.5px;">Method 2 — Import directly from browser</h5>
      {#if onImportBrowser}
        <button class="btn btn-sm" onclick={onImportBrowser}>
          <Icon name="globe" size={13} /> Import from Browser
        </button>
      {/if}
    </div>
    <p class="muted" style="margin: 6px 0 0; font-size: 12.5px; line-height: 1.5;">
      IMD can import supported social-site cookies directly from your local browser profile. For some browsers, you must close every browser window completely before importing.
    </p>
    <ul class="muted" style="margin: 6px 0 0; padding-left: 18px; font-size: 12px; line-height: 1.5;">
      <li>Supports detected profiles for <strong>Google Chrome</strong>, <strong>Microsoft Edge</strong>, <strong>Brave</strong>, and <strong>Firefox</strong>.</li>
      <li>Requires explicit confirmation before reading any browser profile. Only cookies for your selected social platforms (Instagram, Facebook, Threads) are read; passwords, history, bookmarks, autofill, and unrelated cookies are never accessed.</li>
      <li>
        Modern Chrome (127+) on Windows uses <strong>Application-Bound Encryption</strong>, which IMD does not bypass. If direct import is unavailable, use <strong>Method 1</strong> above.
        <button class="link-btn" onclick={() => openLink(CHROME_ABE_BLOG_URL)}>Chrome security details</button>
        ·
        <button class="link-btn" onclick={() => openLink(FIREFOX_PROFILES_HELP_URL)}>Firefox profile guide</button>
      </li>
    </ul>
  </section>

  <p class="muted" style="margin: 0; font-size: 11.5px;">
    Note: Importing a session does not guarantee every private, audience-restricted, or CAPTCHA-protected post can be downloaded if Instagram still restricts access. If verification is requested again, complete it in your browser and export a fresh session.
  </p>
</div>

<style>
  .ig-tutorial {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .ig-method-card {
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--bg-subtle);
    padding: 12px 14px;
  }
  .ig-method-recommended {
    border-color: var(--accent-border);
    background: var(--bg-surface);
  }
  .ig-steps {
    margin: 10px 0 0;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 9px;
    font-size: 12.5px;
    line-height: 1.5;
  }
  .ig-tutorial.compact .ig-steps {
    gap: 7px;
    font-size: 12px;
  }
  .ig-step-body {
    margin-top: 2px;
    color: var(--text-secondary);
  }
  .ig-substeps {
    margin: 4px 0 0;
    padding-left: 18px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .ig-visual-ref {
    margin-top: 8px;
    max-width: 340px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    background: var(--bg-canvas);
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .ig-visual-ref-bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    border-bottom: 1px solid var(--border);
    padding-bottom: 6px;
  }
  .ig-visual-ref-title {
    font-weight: 600;
    font-size: 12px;
    color: var(--text-primary);
  }
  .ig-visual-ref-site {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .ig-visual-ref-controls {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 10px;
  }
  .ig-visual-ref-field {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1;
  }
  .ig-visual-ref-select {
    display: inline-block;
    border: 1px solid var(--accent-border);
    border-radius: var(--radius-sm);
    background: var(--bg-surface);
    color: var(--text-primary);
    font-weight: 600;
    font-size: 11.5px;
    padding: 4px 8px;
  }
  .ig-visual-ref-btn {
    display: inline-block;
    border-radius: var(--radius-sm);
    background: var(--accent);
    color: var(--accent-text);
    font-weight: 600;
    font-size: 11.5px;
    padding: 5px 12px;
  }
  .link-btn {
    background: none;
    border: none;
    padding: 0;
    margin: 0;
    color: var(--accent);
    text-decoration: underline;
    cursor: pointer;
    font: inherit;
  }
  .link-btn:hover {
    color: var(--accent-hover);
  }
</style>
