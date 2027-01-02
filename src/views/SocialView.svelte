<script lang="ts">
  import { onMount } from 'svelte';
  import { open } from '@tauri-apps/plugin-dialog';
  import CustomSelect from '../components/CustomSelect.svelte';
  import Icon from '../components/Icon.svelte';
  import InstagramCookieTutorial from '../components/InstagramCookieTutorial.svelte';
  import BrowserCookieImportModal from '../components/BrowserCookieImportModal.svelte';
  import XSignInModal from '../components/XSignInModal.svelte';
  import { api, onXDiscoveryProgress } from '../lib/api';
  import { isSocialCookieProfile, isXCookieProfile } from '../lib/cookieProfile';
  import { formatBytes, formatDuration } from '../lib/format';
  import { isLosslessImageFormat } from '../lib/settingsDirty';
  import {
    availableSocialCategories,
    classifySocialAssetCategory,
    computeGroupCounts,
    filterSocialAssets,
    flattenDownloadableSocialAssets,
    selectionTriState,
    type SocialMediaCategory,
  } from '../lib/socialFilter';
  import type {
    AppSettings,
    ConversionCapability,
    ConversionOptions,
    CookieProfile,
    EnumerationPageResult,
    SocialBatchRecord,
    SocialDetectedUrl,
    SocialDownloadJob,
    SocialItemDownloadSpec,
    SocialMediaAsset,
    SocialOutputStrategy,
    SocialPlatform,
    SocialPostPreview,
    SocialResolutionState,
    SocialScope,
    SocialSessionVerificationResult,
    TransferQueueItem,
    XDiscoveryProgress,
  } from '../lib/types';

  interface Props {
    settings: AppSettings;
    jobs: SocialDownloadJob[];
    batches: SocialBatchRecord[];
    onRefresh: () => void;
    onOpenSettings: (section: string) => void;
    onSettingsChange?: (next: AppSettings) => Promise<void>;
    onNavigateDownloads?: () => void;
    onStartTutorial?: () => void;
    onSendToDevice?: (items: TransferQueueItem[], sourceLabel: string) => void;
  }

  let { settings, jobs, batches, onRefresh, onOpenSettings, onSettingsChange, onNavigateDownloads, onStartTutorial, onSendToDevice }: Props = $props();

  interface AssetSelectionState {
    selected: boolean;
    variantId: string;
    targetFormat: string; // 'original' or normalized format
    customOverride: boolean;
    expandedOptions: boolean;
    imageQuality: number;
    imageWidth: number | null;
    imageHeight: number | null;
    backgroundColor: string;
    videoCodec: string;
    audioCodec: string;
    videoCrf: number;
    videoResolution: string;
    videoFps: number | null;
    audioBitrate: number;
  }

  let inputText = $state('');
  let detectedUrls = $state<SocialDetectedUrl[]>([]);
  let unsupportedUrls = $state<string[]>([]);
  let previews = $state<SocialPostPreview[]>([]);
  let assetStates = $state<Record<string, AssetSelectionState>>({});
  let validOutputsCache = $state<Record<string, ConversionCapability[]>>({});

  let resolving = $state(false);
  let retryingSessionUrl = $state<string | null>(null);
  let verifyingPostUrl = $state<string | null>(null);
  let queueing = $state(false);
  let errorMsg = $state('');
  let feedback = $state('');
  let socialCookieProfileValid = $state(false);
  let xCookieProfileCount = $state(0);
  let showTutorialModal = $state(false);
  let showBrowserImportModal = $state(false);
  let showXSignInModal = $state(false);
  let browserImportScopes = $state<SocialScope[]>(['instagram']);
  let activeTutorialPostKeys = $state<Set<string>>(new Set());
  let verifyResultsByUrl = $state<Record<string, SocialSessionVerificationResult>>({});
  let cookieCheckTick = $state(0);

  // X Account Enumeration controls
  let xDiscoveryMode = $state<'all_posts_and_reposts' | 'media_tab_only' | 'single_post'>('all_posts_and_reposts');
  let xModeUserPinned = $state(false);
  let xMediaFilter = $state<'all' | 'images' | 'videos' | 'gifs'>('all');
  let xIncludeReplies = $state(false);
  let xIncludeQuotes = $state(true);
  let xMaxItemsOverride = $state<number>(500);
  let xShowDiagnostics = $state(false);
  let xProgress = $state<XDiscoveryProgress | null>(null);
  let xLastEnumResult = $state<EnumerationPageResult | null>(null);
  let xActiveHandle = $state('');
  let xSeenAssetIds = $state<Set<string>>(new Set());

  // Multi-select live media-type filters (empty set = All)
  let activeCategoryFilters = $state<Set<SocialMediaCategory>>(new Set());
  let lightboxVideoEl = $state<HTMLVideoElement | null>(null);

  // Full-size Lightbox Preview state (opening preview never starts a download)
  let lightboxIndex = $state<number | null>(null);
  let lightboxZoom = $state(false);

  function releaseLightboxMedia() {
    if (lightboxVideoEl) {
      try {
        lightboxVideoEl.pause();
        lightboxVideoEl.removeAttribute('src');
        lightboxVideoEl.load();
      } catch {
        // Ignore cleanup failures
      }
    }
  }

  function openLightbox(key: string) {
    const idx = visibleAssets.findIndex((e) => e.key === key);
    if (idx >= 0) {
      releaseLightboxMedia();
      lightboxZoom = false;
      lightboxIndex = idx;
    }
  }

  function closeLightbox() {
    releaseLightboxMedia();
    lightboxIndex = null;
    lightboxZoom = false;
  }

  function stepLightbox(delta: number) {
    if (lightboxIndex === null || visibleAssets.length === 0) return;
    releaseLightboxMedia();
    lightboxZoom = false;
    const len = visibleAssets.length;
    lightboxIndex = (lightboxIndex + delta + len) % len;
  }

  function handleLightboxKeydown(e: KeyboardEvent) {
    if (lightboxIndex === null) return;
    if (e.key === 'Escape') closeLightbox();
    else if (e.key === 'ArrowLeft') stepLightbox(-1);
    else if (e.key === 'ArrowRight') stepLightbox(1);
  }

  onMount(() => {
    let unlisten: (() => void) | null = null;
    onXDiscoveryProgress((prog) => {
      xProgress = prog;
    }).then((fn) => {
      unlisten = fn;
    }).catch(() => {});
    return () => {
      unlisten?.();
    };
  });

  $effect(() => {
    const _tick = cookieCheckTick;
    void _tick;
    api
      .listCookieProfiles()
      .then((profiles) => {
        socialCookieProfileValid = profiles.some(
          (p) => p.enabled !== false && p.status !== 'missing_file' && p.status !== 'empty' && isSocialCookieProfile(p),
        );
        xCookieProfileCount = profiles.filter(
          (p) => p.enabled !== false && p.status !== 'missing_file' && p.status !== 'empty' && isXCookieProfile(p),
        ).length;
      })
      .catch(() => {
        socialCookieProfileValid = false;
        xCookieProfileCount = 0;
      });
  });

  let authorizedSessionReady = $derived(
    Boolean(socialCookieProfileValid && (settings.social_auth_enabled || xCookieProfileCount > 0)),
  );

  let detectedXProfiles = $derived(
    detectedUrls.filter((d) => d.platform === 'x' && d.is_profile_url),
  );
  let detectedXPosts = $derived(
    detectedUrls.filter((d) => d.platform === 'x' && !d.is_profile_url),
  );
  let primaryXProfile = $derived(detectedXProfiles[0] ?? null);

  $effect(() => {
    if (primaryXProfile && !xModeUserPinned) {
      xDiscoveryMode = primaryXProfile.normalized_url.toLowerCase().endsWith('/media')
        ? 'media_tab_only'
        : 'all_posts_and_reposts';
    } else if (!primaryXProfile && detectedXPosts.length > 0 && !xModeUserPinned) {
      xDiscoveryMode = 'single_post';
    }
  });

  // Batch controls
  let batchMode = $state<'individual' | 'original' | 'convert'>('individual');
  let batchFormat = $state('jpg');
  let outputStrategy = $state<SocialOutputStrategy>('separate');
  let combineSubMode = $state<'combine_pdf' | 'combine_contact_sheet' | 'combine_video' | 'combine_animated_gif'>('combine_pdf');
  let retainIndividuals = $state(true);
  let allowReencodeCombine = $state(false);
  let saveSidecar = $state(false);
  let destDir = $state('');
  let packageName = $state('');
  let activeCaptionPostKeys = $state<Set<string>>(new Set());

  let initialized = false;
  $effect(() => {
    if (!initialized) {
      destDir = settings.social_output_dir || settings.output_dir;
      saveSidecar = settings.social_save_metadata_sidecar;
      xMaxItemsOverride = settings.x_max_profile_items || 500;
      initialized = true;
    }
  });

  // Live lightweight detection as user pastes or types
  $effect(() => {
    const txt = inputText.trim();
    if (!txt) {
      detectedUrls = [];
      unsupportedUrls = [];
      return;
    }
    const timer = setTimeout(() => {
      api
        .socialDetectUrls(txt)
        .then(([det, unsup]) => {
          detectedUrls = det;
          unsupportedUrls = unsup;
        })
        .catch(() => {});
    }, 200);
    return () => clearTimeout(timer);
  });

  function postKey(p: SocialPostPreview): string {
    return `${p.platform}:${p.post_id}`;
  }

  function assetKey(p: SocialPostPreview, a: SocialMediaAsset): string {
    return `${p.platform}:${p.post_id}:${a.asset_id}`;
  }

  function defaultAssetState(a: SocialMediaAsset): AssetSelectionState {
    const defaultFmt =
      a.media_type === 'image'
        ? settings.social_default_image_format || 'original'
        : settings.social_default_video_format || 'original';
    return {
      selected: a.downloadable,
      variantId: a.variants[0]?.variant_id || '',
      targetFormat: defaultFmt,
      customOverride: false,
      expandedOptions: false,
      imageQuality: settings.social_default_image_quality || 100,
      imageWidth: null,
      imageHeight: null,
      backgroundColor: '#ffffff',
      videoCodec: 'auto',
      audioCodec: 'auto',
      videoCrf: 21,
      videoResolution: settings.social_default_video_resolution || 'best',
      videoFps: null,
      audioBitrate: 192,
    };
  }

  async function ensureCapabilities(fmt: string) {
    const key = fmt.toLowerCase();
    if (!key || validOutputsCache[key]) return;
    try {
      const caps = await api.universalListValidOutputs(key, false);
      validOutputsCache = { ...validOutputsCache, [key]: caps };
    } catch {
      validOutputsCache = { ...validOutputsCache, [key]: [] };
    }
  }

  let detectedCounts = $derived.by(() => {
    const c = { instagram: 0, threads: 0, facebook: 0, x: 0, generic_web: 0 };
    for (const d of detectedUrls) {
      if (d.platform in c) c[d.platform]++;
    }
    return c;
  });

  let allDownloadableAssets = $derived.by(() => flattenDownloadableSocialAssets(previews));
  let categoryOptions = $derived.by(() => availableSocialCategories(allDownloadableAssets));
  let visibleAssets = $derived.by(() => filterSocialAssets(allDownloadableAssets, activeCategoryFilters));

  let lightboxItem = $derived(
    lightboxIndex !== null && visibleAssets[lightboxIndex]
      ? visibleAssets[lightboxIndex]
      : null,
  );

  let selectedItems = $derived(
    allDownloadableAssets.filter((entry) => assetStates[entry.key]?.selected),
  );
  let visibleTriState = $derived(
    selectionTriState(visibleAssets.map((e) => e.key), (k) => Boolean(assetStates[k]?.selected)),
  );
  let selectAllCheckEl = $state<HTMLInputElement | null>(null);
  $effect(() => {
    if (selectAllCheckEl) {
      selectAllCheckEl.indeterminate = visibleTriState === 'indeterminate';
    }
  });

  function toggleCategoryFilter(cat: SocialMediaCategory | 'all') {
    if (cat === 'all') {
      activeCategoryFilters = new Set();
      return;
    }
    const next = new Set(activeCategoryFilters);
    if (next.has(cat)) next.delete(cat);
    else next.add(cat);
    activeCategoryFilters = next;
  }

  function selectVisibleAssets(selectedVal: boolean) {
    const next = { ...assetStates };
    for (const entry of visibleAssets) {
      const cur = next[entry.key] ?? defaultAssetState(entry.asset);
      next[entry.key] = { ...cur, selected: selectedVal };
    }
    assetStates = next;
  }

  function invertVisibleAssets() {
    const next = { ...assetStates };
    for (const entry of visibleAssets) {
      const cur = next[entry.key] ?? defaultAssetState(entry.asset);
      next[entry.key] = { ...cur, selected: !cur.selected };
    }
    assetStates = next;
  }

  let selectedAllImages = $derived(
    selectedItems.length > 0 && selectedItems.every((e) => e.asset.media_type === 'image'),
  );
  let selectedAllVideos = $derived(
    selectedItems.length > 0 && selectedItems.every((e) => e.asset.media_type === 'video'),
  );

  let effectiveStrategy = $derived<SocialOutputStrategy>(
    outputStrategy === 'separate' || outputStrategy === 'zip_package'
      ? outputStrategy
      : combineSubMode,
  );

  let batchFormatOptions = $derived.by(() => {
    const seen = new Map<string, string>();
    for (const entry of selectedItems) {
      const caps = validOutputsCache[entry.asset.original_format.toLowerCase()] || [];
      for (const c of caps) {
        seen.set(c.output_format, c.output_display_name);
      }
    }
    return Array.from(seen.entries()).map(([format, label]) => ({ format, label }));
  });

  async function pasteClipboard() {
    errorMsg = '';
    feedback = '';
    try {
      const txt = (await api.readClipboardText())?.trim() ?? '';
      if (!txt) {
        feedback = 'Clipboard is empty or does not contain text.';
        return;
      }
      inputText = inputText.trim() ? `${inputText.trim()}\n${txt}` : txt;
      feedback = 'Pasted from clipboard.';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function pickDestDir() {
    const picked = await open({ directory: true, defaultPath: destDir || settings.output_dir });
    if (typeof picked === 'string') destDir = picked;
  }

  async function resolveAll(forceRefresh = false, singleUrl?: string) {
    const target = (singleUrl ?? inputText).trim();
    if (!target) {
      errorMsg = 'Paste one or more Instagram, Threads, or Facebook URLs first.';
      return;
    }
    resolving = true;
    errorMsg = '';
    feedback = '';
    try {
      const res = await api.socialResolveText(target, forceRefresh, true);
      if (singleUrl && res.previews.length > 0) {
        const updated = res.previews[0];
        const pk = postKey(updated);
        const idx = previews.findIndex((p) => postKey(p) === pk || p.original_url === updated.original_url);
        if (idx >= 0) {
          previews = previews.map((p, i) => (i === idx ? updated : p));
        } else {
          previews = [updated, ...previews];
        }
      } else {
        previews = res.previews;
      }
      const nextStates: Record<string, AssetSelectionState> = { ...assetStates };
      for (const p of res.previews) {
        for (const a of p.assets) {
          const k = assetKey(p, a);
          if (!nextStates[k]) nextStates[k] = defaultAssetState(a);
          await ensureCapabilities(a.original_format);
        }
      }
      assetStates = nextStates;
      if (res.previews.length === 0) {
        feedback = 'No supported Instagram, Threads, or Facebook URLs were found in the input.';
      } else {
        const ready = res.previews.filter((p) => p.resolution_state === 'download_ready' || (p.media_downloadable && !p.resolution_state)).length;
        const resolved = res.previews.filter((p) => p.resolution_state === 'media_resolved').length;
        const previewOnly = res.previews.filter((p) => p.resolution_state === 'preview_only').length;
        const verifyReq = res.previews.filter((p) => p.resolution_state === 'awaiting_verification' || p.error_kind === 'challenge_or_anti_bot').length;
        const authReq = res.previews.filter((p) => p.resolution_state === 'login_required' || p.status === 'awaiting_authorization').length;
        const rateLim = res.previews.filter((p) => p.resolution_state === 'rate_limited' || p.error_kind === 'rate_limited').length;
        const failed = res.previews.filter((p) =>
          p.resolution_state === 'media_unavailable' || p.resolution_state === 'unsupported' || (!p.resolution_state && !p.media_downloadable && p.status === 'failed'),
        ).length;
        const parts: string[] = [];
        if (ready > 0) parts.push(`${ready} public download-ready`);
        if (resolved > 0) parts.push(`${resolved} media resolved`);
        if (previewOnly > 0) parts.push(`${previewOnly} preview only`);
        if (verifyReq > 0) parts.push(`${verifyReq} awaiting browser verification`);
        if (authReq > 0) parts.push(`${authReq} awaiting authorization`);
        if (rateLim > 0) parts.push(`${rateLim} rate limited`);
        if (failed > 0) parts.push(`${failed} unavailable`);
        feedback = parts.length > 0 ? parts.join(' · ') : `Checked ${res.previews.length} post(s).`;
      }
    } catch (e) {
      errorMsg = String(e);
    } finally {
      resolving = false;
    }
  }

  function togglePostTutorial(key: string) {
    const next = new Set(activeTutorialPostKeys);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    activeTutorialPostKeys = next;
  }

  async function persistSocialCookieProfile(_prof: CookieProfile) {
    // Profiles are independently enabled/ordered automatically; no single global active profile required.
    cookieCheckTick++;
  }

  async function toggleAuthenticatedFallback(enabled: boolean) {
    const next: AppSettings = {
      ...$state.snapshot(settings),
      social_auth_enabled: enabled,
    };
    if (onSettingsChange) {
      await onSettingsChange(next);
    } else {
      await api.saveSettings(next);
    }
    feedback = enabled
      ? 'Optional authenticated fallback enabled. You can now click Retry with Authorized Session.'
      : 'Optional authenticated fallback disabled.';
  }

  async function importNetscapeForSocial(platform?: SocialPlatform) {
    const selected = await open({
      filters: [{ name: 'Netscape cookies.txt / JSON', extensions: ['txt', 'json'] }],
    });
    if (typeof selected !== 'string') return;
    errorMsg = '';
    feedback = '';
    try {
      const label = platform ? `${platformLabel(platform)} - Chrome` : 'Instagram - Chrome';
      const scopes: SocialScope[] =
        platform && platform !== 'generic_web' ? [platform] : ['instagram', 'facebook', 'threads', 'x'];
      const prof = await api.importSocialCookieFile(selected, label, scopes);
      await persistSocialCookieProfile(prof);
      showTutorialModal = false;
      feedback = `Imported "${prof.label}" (${prof.cookie_count} cookie(s), encrypted locally). ${settings.social_auth_enabled ? 'Click Verify Session or Retry with Authorized Session.' : 'Enable "Enable optional authenticated fallback" below, then click Retry with Authorized Session.'}`;
    } catch (e) {
      errorMsg = `Cookie import failed: ${e}`;
    }
  }

  function openBrowserImport(platform?: SocialPlatform) {
    browserImportScopes = platform && platform !== 'generic_web' ? [platform] : ['instagram'];
    showTutorialModal = false;
    showBrowserImportModal = true;
  }

  async function handleBrowserImported(prof: CookieProfile) {
    showBrowserImportModal = false;
    errorMsg = '';
    await persistSocialCookieProfile(prof);
    feedback = `Imported "${prof.label}" (${prof.cookie_count} cookie(s), encrypted locally). ${settings.social_auth_enabled ? 'Click Verify Session or Retry with Authorized Session.' : 'Enable "Enable optional authenticated fallback" below, then click Retry with Authorized Session.'}`;
  }

  async function verifySessionAgainstPost(post: SocialPostPreview) {
    verifyingPostUrl = post.permalink;
    errorMsg = '';
    feedback = '';
    try {
      const res = await api.socialVerifySession(
        settings.active_social_cookie_profile_id,
        post.permalink,
      );
      verifyResultsByUrl = { ...verifyResultsByUrl, [post.permalink]: res };
      if (res.preview) {
        const updated = res.preview;
        const pk = postKey(updated);
        const idx = previews.findIndex((p) => postKey(p) === pk || p.permalink === post.permalink);
        if (idx >= 0) {
          previews = previews.map((p, i) => (i === idx ? updated : p));
        }
        const nextStates: Record<string, AssetSelectionState> = { ...assetStates };
        for (const a of updated.assets) {
          const k = assetKey(updated, a);
          if (!nextStates[k]) nextStates[k] = defaultAssetState(a);
          await ensureCapabilities(a.original_format);
        }
        assetStates = nextStates;
      }
      feedback = `${res.label}: ${res.message}`;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      verifyingPostUrl = null;
    }
  }

  async function retryWithAuthorizedSession(url: string) {
    retryingSessionUrl = url;
    errorMsg = '';
    feedback = '';
    try {
      const updated = await api.socialRetryWithAuthorizedSession(url);
      const pk = postKey(updated);
      const idx = previews.findIndex((p) => postKey(p) === pk || p.permalink === url || p.original_url === url);
      if (idx >= 0) {
        previews = previews.map((p, i) => (i === idx ? updated : p));
      } else {
        previews = [updated, ...previews];
      }
      const nextStates: Record<string, AssetSelectionState> = { ...assetStates };
      for (const a of updated.assets) {
        const k = assetKey(updated, a);
        if (!nextStates[k]) nextStates[k] = defaultAssetState(a);
        await ensureCapabilities(a.original_format);
      }
      assetStates = nextStates;
      const st = effectiveState(updated);
      feedback = updated.media_downloadable
        ? `Authorized session resolved ${updated.assets.length} item(s).`
        : `${resolutionStateLabel(st)}: ${updated.error_message || 'Session did not grant access.'}`;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      retryingSessionUrl = null;
    }
  }

  function dismissPreview(post: SocialPostPreview) {
    const pk = postKey(post);
    previews = previews.filter((p) => postKey(p) !== pk);
  }

  function setAllSelection(mode: 'all' | 'none' | 'images' | 'videos' | 'gifs') {
    const next = { ...assetStates };
    for (const entry of allDownloadableAssets) {
      const cur = next[entry.key] ?? defaultAssetState(entry.asset);
      const kind = entry.asset.media_kind || entry.asset.media_type;
      let sel = false;
      if (mode === 'all') sel = true;
      else if (mode === 'images') sel = entry.asset.media_type === 'image';
      else if (mode === 'videos') sel = entry.asset.media_type === 'video' && kind !== 'gif';
      else if (mode === 'gifs') sel = kind === 'gif';
      next[entry.key] = { ...cur, selected: sel };
    }
    assetStates = next;
  }

  function applyBatchSettings() {
    if (batchMode === 'individual') {
      feedback = 'Using individual per-item settings.';
      return;
    }
    const next = { ...assetStates };
    let applied = 0;
    for (const entry of selectedItems) {
      const cur = next[entry.key] ?? defaultAssetState(entry.asset);
      if (batchMode === 'original') {
        next[entry.key] = { ...cur, targetFormat: 'original', customOverride: false };
        applied++;
      } else if (batchMode === 'convert') {
        const caps = validOutputsCache[entry.asset.original_format.toLowerCase()] || [];
        if (caps.some((c) => c.output_format === batchFormat)) {
          next[entry.key] = { ...cur, targetFormat: batchFormat, customOverride: false };
          applied++;
        }
      }
    }
    assetStates = next;
    feedback =
      batchMode === 'original'
        ? `Set ${applied} selected item(s) to Original.`
        : `Applied ${batchFormat.toUpperCase()} to ${applied} compatible selected item(s).`;
  }

  function buildConversionOptions(st: AssetSelectionState): ConversionOptions {
    return {
      image_quality: st.imageQuality,
      image_width: st.imageWidth,
      image_height: st.imageHeight,
      preserve_aspect_ratio: true,
      allow_upscale: false,
      background_color: st.backgroundColor,
      preserve_transparency: st.targetFormat !== 'jpg' && st.targetFormat !== 'bmp',
      lossless: false,
      preserve_animation: true,
      video_codec: st.videoCodec,
      audio_codec: st.audioCodec,
      video_crf: st.videoCrf,
      video_bitrate_kbps: null,
      video_resolution: st.videoResolution,
      video_fps: st.videoFps,
      remux_if_compatible: true,
      keep_subtitles: true,
      preserve_chapters: true,
      audio_track_index: null,
      subtitle_track_index: null,
      audio_bitrate_kbps: st.audioBitrate,
      audio_sample_rate: null,
      audio_channels: null,
      preserve_metadata: true,
      pdf_page_size: 'A4',
      doc_standalone_html: true,
      doc_sanitize_html: true,
      compression_level: 6,
      preserve_dir_structure: true,
      archive_password: null,
    };
  }

  function toSpec(post: SocialPostPreview, asset: SocialMediaAsset, st: AssetSelectionState): SocialItemDownloadSpec {
    const chosenVar =
      asset.variants.find((v) => v.variant_id === st.variantId) || asset.variants[0] || null;
    return {
      post_permalink: asset.post_permalink ?? post.permalink,
      platform: post.platform,
      post_id: asset.status_id ?? post.post_id,
      author_name: post.author_name,
      username: post.username,
      caption: post.caption,
      published_at: post.published_at,
      asset_index: asset.index,
      asset_id: asset.asset_id,
      media_type: asset.media_type,
      original_format: asset.original_format,
      filename_hint: asset.filename_hint,
      variant_id: chosenVar?.variant_id || null,
      target_format: st.targetFormat || 'original',
      conversion_options:
        st.targetFormat && st.targetFormat !== 'original'
          ? buildConversionOptions(st)
          : null,
      ephemeral_url: chosenVar?.url ?? asset.media_url ?? null,
      is_ytdlp_source: chosenVar?.is_ytdlp_format ?? false,
      ytdlp_format_id: chosenVar?.ytdlp_format_id ?? null,
    };
  }

  async function enqueueSelection(
    singleEntry?: { post: SocialPostPreview; asset: SocialMediaAsset; key: string },
    allDiscovered = false,
  ) {
    errorMsg = '';
    feedback = '';
    const entries = singleEntry
      ? [singleEntry]
      : allDiscovered
        ? allDownloadableAssets
        : selectedItems;
    if (entries.length === 0) {
      errorMsg = 'Select at least one media item to download.';
      return;
    }
    const strategy: SocialOutputStrategy = singleEntry ? 'separate' : effectiveStrategy;
    queueing = true;
    try {
      const items = entries.map((e) => toSpec(e.post, e.asset, assetStates[e.key] ?? defaultAssetState(e.asset)));
      const res = await api.socialEnqueueBatch({
        items,
        strategy,
        retain_individual_files: retainIndividuals,
        destination_dir: destDir || settings.output_dir,
        folder_template: settings.social_folder_template,
        conflict_policy: settings.conflict_policy,
        save_metadata_sidecar: saveSidecar,
        package_name: packageName.trim() || null,
        allow_reencode_combine: allowReencodeCombine,
        use_authenticated_session: entries.some((e) => e.post.used_authenticated_session),
      });
      const note =
        res.skipped_duplicates > 0
          ? ` (${res.skipped_duplicates} duplicate active item(s) skipped)`
          : '';
      feedback = `Added ${res.jobs.length} item(s) to the centralized download queue${note}.`;
      onRefresh();
    } catch (e) {
      errorMsg = String(e);
    } finally {
      queueing = false;
    }
  }

  function platformLabel(p: SocialPlatform): string {
    if (p === 'instagram') return 'Instagram';
    if (p === 'threads') return 'Threads';
    if (p === 'facebook') return 'Facebook';
    if (p === 'x') return 'X';
    return 'Public Media Page';
  }

  function loginUrl(p: SocialPlatform): string {
    if (p === 'instagram') return 'https://www.instagram.com/accounts/login/';
    if (p === 'threads') return 'https://www.threads.com/login/';
    if (p === 'x') return 'https://x.com/i/flow/login';
    if (p === 'generic_web') return '';
    return 'https://www.facebook.com/login/';
  }

  async function enumerateXProfile(continueDiscovery = false) {
    const targetUrl = primaryXProfile?.raw_url || inputText.split(/\r?\n/).map((l) => l.trim()).find((l) => /^https?:\/\//i.test(l));
    if (!targetUrl) {
      errorMsg = 'Paste an X profile URL (e.g. https://x.com/handle or https://x.com/handle/media) first.';
      return;
    }
    const handle = primaryXProfile?.username || primaryXProfile?.post_id || '';
    xActiveHandle = handle;
    resolving = true;
    errorMsg = '';
    xProgress = null;
    if (!continueDiscovery) {
      xLastEnumResult = null;
      xSeenAssetIds = new Set();
    }
    feedback = continueDiscovery
      ? `Continuing X discovery for @${handle}…`
      : `Discovering X media (${xDiscoveryMode === 'media_tab_only' ? 'Media Tab Only' : 'All Posts & Reposts'})…`;
    try {
      const effectiveCap = Math.max(1, Math.min(10000, Number(xMaxItemsOverride) || settings.x_max_profile_items || 500));
      const res = await api.socialEnumerateXProfile({
        url: targetUrl,
        mode: xDiscoveryMode,
        mediaFilter: xMediaFilter,
        includeReplies: xIncludeReplies,
        includeQuotes: xIncludeQuotes,
        maxItems: effectiveCap,
        resumeFromSaved: continueDiscovery,
        cursorOverride: continueDiscovery ? (xLastEnumResult?.next_cursor ?? null) : null,
      });
      xLastEnumResult = res;
      const nextSeen = new Set(xSeenAssetIds);
      const nextStates: Record<string, AssetSelectionState> = { ...assetStates };
      let addedItems = 0;

      const merged = continueDiscovery ? [...previews] : [];
      for (const p of res.items) {
        const freshAssets = p.assets.filter((a) => {
          const id = `${p.platform}:${p.post_id}:${a.asset_id}`;
          if (nextSeen.has(id)) return false;
          nextSeen.add(id);
          return true;
        });
        if (freshAssets.length === 0 && continueDiscovery) continue;
        const cleanedPost = continueDiscovery ? { ...p, assets: freshAssets } : p;
        const pk = postKey(cleanedPost);
        const existingIdx = merged.findIndex((m) => postKey(m) === pk);
        if (existingIdx >= 0 && continueDiscovery) {
          merged[existingIdx] = { ...merged[existingIdx], assets: [...merged[existingIdx].assets, ...cleanedPost.assets] };
        } else {
          merged.push(cleanedPost);
        }
        for (const a of cleanedPost.assets) {
          const k = assetKey(cleanedPost, a);
          if (!nextStates[k]) nextStates[k] = defaultAssetState(a);
          await ensureCapabilities(a.original_format);
          addedItems++;
        }
      }
      previews = merged;
      assetStates = nextStates;
      xSeenAssetIds = nextSeen;
      if (res.partial_error && addedItems === 0) {
        errorMsg = res.partial_error;
        feedback = '';
      } else {
        const pageNote = `${res.pages_fetched ?? 0} page(s)`;
        const capUsed = Math.max(1, Math.min(10000, Number(xMaxItemsOverride) || settings.x_max_profile_items || 500));
        const capNote = res.cap_reached ? ` · limit ${capUsed} reached (more may exist)` : '';
        const dupNote = (res.duplicate_count ?? 0) > 0 ? ` · ${res.duplicate_count} duplicate(s) skipped` : '';
        const skipNote = (res.skipped_count ?? 0) > 0 ? ` · ${res.skipped_count} unavailable skipped` : '';
        feedback = `${continueDiscovery ? 'Added' : 'Discovered'} ${addedItems} unique media item(s) across ${pageNote}${dupNote}${capNote}${skipNote}.`;
      }
    } catch (e) {
      errorMsg = String(e);
      feedback = '';
    } finally {
      resolving = false;
      xActiveHandle = '';
    }
  }

  async function resolveGenericPublicPage(paginate: boolean) {
    const firstUrl = inputText
      .split(/\r?\n/)
      .map((l) => l.trim())
      .find((l) => /^https?:\/\//i.test(l));
    if (!firstUrl) {
      errorMsg = 'Paste a public http:// or https:// media page URL first.';
      return;
    }
    if (/^https?:\/\/(?:(?:www|mobile)\.)?(?:x|twitter|fxtwitter|vxtwitter)\.com(?:\/|$|\?)|^https?:\/\/t\.co\//i.test(firstUrl)) {
      await enumerateXProfile(false);
      return;
    }
    resolving = true;
    errorMsg = '';
    feedback = paginate ? 'Discovering pages…' : '';
    try {
      const res = await api.socialResolveGenericPage(firstUrl, paginate);
      previews = res.items;
      const nextStates: Record<string, AssetSelectionState> = { ...assetStates };
      for (const p of res.items) {
        for (const a of p.assets) {
          const k = assetKey(p, a);
          if (!nextStates[k]) nextStates[k] = defaultAssetState(a);
          await ensureCapabilities(a.original_format);
        }
      }
      assetStates = nextStates;
      const total = res.items.reduce((acc, p) => acc + p.assets.length, 0);
      feedback = res.partial_error
        ? `Partial discovery: ${total} item(s) found — ${res.partial_error}`
        : `Discovered ${total} media item(s) across ${res.items.length} page(s).`;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      resolving = false;
    }
  }

  function methodBadge(method: string): string {
    switch (method) {
      case 'public_embed':
      case 'authenticated_public_embed': return method.startsWith('authenticated_') ? 'Embed Page (Session)' : 'Public Embed Page';
      case 'public_page': return 'Public Page';
      case 'authenticated_page':
      case 'authenticated_public_page': return 'Page (Session)';
      case 'ytdlp_public': return 'yt-dlp (Public)';
      case 'ytdlp_authenticated': return 'yt-dlp (Session)';
      case 'gallery_dl_public': return 'gallery-dl (Public)';
      case 'gallery_dl_authenticated': return 'gallery-dl (Session)';
      case 'oembed_preview': return 'oEmbed Preview Only';
      case 'x_public_syndication': return 'X Public Syndication';
      case 'x_graphql_timeline': return 'X All Posts & Reposts';
      case 'x_graphql_media_tab': return 'X Media Tab';
      case 'x_ytdlp_public': return 'X yt-dlp (Public)';
      case 'x_ytdlp_authorized': return 'X yt-dlp (Session)';
      default: return method;
    }
  }

  function effectiveState(post: SocialPostPreview): SocialResolutionState {
    if (post.resolution_state) return post.resolution_state;
    if (post.media_downloadable) return post.media_validated ? 'download_ready' : 'media_resolved';
    if (post.error_kind === 'challenge_or_anti_bot') return 'awaiting_verification';
    if (post.error_kind === 'rate_limited') return 'rate_limited';
    if (post.status === 'awaiting_authorization') return 'login_required';
    if (post.oembed_available || post.caption || post.thumbnail_url) return 'preview_only';
    return 'media_unavailable';
  }

  function resolutionStateLabel(state: SocialResolutionState): string {
    switch (state) {
      case 'post_identified': return 'Post identified';
      case 'preview_only': return 'Preview only';
      case 'media_resolved': return 'Original media resolved';
      case 'download_ready': return 'Public download-ready';
      case 'awaiting_verification': return 'Awaiting browser verification';
      case 'login_required': return 'Awaiting authorization';
      case 'rate_limited': return 'Rate limited';
      case 'unsupported': return 'Unsupported';
      case 'media_unavailable': return 'Media unavailable';
    }
  }

  function resolutionStateClass(state: SocialResolutionState): string {
    switch (state) {
      case 'download_ready': return 'badge-ok';
      case 'media_resolved': return 'badge-info';
      case 'preview_only':
      case 'awaiting_verification':
      case 'login_required':
      case 'rate_limited': return 'badge-warn';
      case 'unsupported':
      case 'media_unavailable': return 'badge-err';
      default: return 'badge-accent';
    }
  }

  function jobStatusBadge(status: string): string {
    switch (status) {
      case 'completed': return 'badge-ok';
      case 'failed': return 'badge-err';
      case 'awaiting_authorization':
      case 'paused':
      case 'cancelled': return 'badge-warn';
      case 'downloading':
      case 'converting':
      case 'verifying':
      case 'resolving': return 'badge-info';
      default: return 'badge-accent';
    }
  }

  function jobStatusLabel(status: string): string {
    switch (status) {
      case 'preview_ready': return 'Preview ready';
      case 'awaiting_authorization': return 'Awaiting authorization';
      case 'resolving': return 'Resolving';
      case 'pending': return 'Pending';
      case 'downloading': return 'Downloading';
      case 'converting': return 'Converting';
      case 'verifying': return 'Verifying';
      case 'paused': return 'Paused';
      case 'completed': return 'Completed';
      case 'failed': return 'Failed';
      case 'cancelled': return 'Cancelled';
      default: return status;
    }
  }

  function strategyLabel(s: SocialOutputStrategy): string {
    switch (s) {
      case 'zip_package': return 'ZIP Package';
      case 'combine_pdf': return 'Combined PDF';
      case 'combine_contact_sheet': return 'Contact Sheet';
      case 'combine_video': return 'Combined Video';
      case 'combine_animated_gif': return 'Animated GIF';
      default: return 'Separate Files';
    }
  }

  function toggleCaption(key: string) {
    const next = new Set(activeCaptionPostKeys);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    activeCaptionPostKeys = next;
  }

  function updateAssetState(key: string, patch: Partial<AssetSelectionState>, base: SocialMediaAsset) {
    const cur = assetStates[key] ?? defaultAssetState(base);
    assetStates = { ...assetStates, [key]: { ...cur, ...patch } };
  }

  async function clearHistory() {
    errorMsg = '';
    try {
      const n = await api.socialClearHistory();
      feedback = `Cleared ${n} finished queue record(s). Downloaded files on disk were kept untouched.`;
      onRefresh();
    } catch (e) {
      errorMsg = String(e);
    }
  }
</script>

<header class="page-header" data-tour="social-header">
  <div>
    <h1 class="page-title">Social Media</h1>
    <p class="page-subtitle">
      Anonymous-first extraction for public Instagram, Threads, Facebook, and X posts, plus additional compatible public media pages. Login is requested only when the platform requires it.
    </p>
  </div>
  <div class="row" style="gap: 8px;" data-tour="social-header-actions">
    {#if onStartTutorial}
      <button class="btn btn-ghost btn-sm" onclick={onStartTutorial} title="Open Social Media tutorial">
        <Icon name="help" size={14} /> Tutorial
      </button>
    {/if}
    {#if onNavigateDownloads}
      <button class="btn btn-sm" onclick={onNavigateDownloads}>
        <Icon name="download" size={14} /> Manage in Downloads
      </button>
    {/if}
    <button class="btn btn-ghost btn-sm" onclick={() => (showTutorialModal = true)} title="Step-by-step guide to importing Instagram cookies">
      <Icon name="help" size={13} /> How to import cookies
    </button>
    <button class="btn btn-ghost btn-sm" data-tour="social-auth-link" onclick={() => onOpenSettings('social')} title="Optional social authentication settings">
      <Icon name="lock" size={13} /> Auth
    </button>
    <button class="btn" onclick={onRefresh}><Icon name="refresh" size={14} /> Refresh</button>
  </div>
</header>

<div class="page-body">
  {#if errorMsg}
    <div class="notice notice-err" style="display: flex; justify-content: space-between; align-items: center; gap: 10px;">
      <span>{errorMsg}</span>
      <button type="button" class="btn btn-ghost btn-sm" aria-label="Dismiss error" onclick={() => (errorMsg = '')}><Icon name="x" size={12} /></button>
    </div>
  {/if}
  {#if feedback}
    <div class="notice notice-ok" style="display: flex; justify-content: space-between; align-items: center; gap: 10px;">
      <span>{feedback}</span>
      <button type="button" class="btn btn-ghost btn-sm" aria-label="Dismiss message" onclick={() => (feedback = '')}><Icon name="x" size={12} /></button>
    </div>
  {/if}

  <!-- Input panel -->
  <section class="panel" data-tour="social-input">
    <div class="row" style="justify-content: space-between; margin-bottom: 8px; flex-wrap: wrap; gap: 8px;">
      <div style="font-weight: 600; font-size: 13.5px;">Paste links or text containing URLs</div>
      <div class="row" style="gap: 6px; flex-wrap: wrap;">
        {#if detectedCounts.instagram > 0}
          <span class="badge badge-accent">Instagram: {detectedCounts.instagram}</span>
        {/if}
        {#if detectedCounts.threads > 0}
          <span class="badge badge-info">Threads: {detectedCounts.threads}</span>
        {/if}
        {#if detectedCounts.facebook > 0}
          <span class="badge badge-ok">Facebook: {detectedCounts.facebook}</span>
        {/if}
        {#if detectedCounts.x > 0}
          <span class="badge badge-accent">X: {detectedCounts.x}</span>
        {/if}
      </div>
    </div>

    <textarea
      class="textarea"
      placeholder="Paste Instagram (/p/, /reel/), Threads (@user/post/...), Facebook (/reel/, /watch/?v=...), X (x.com/user/status/...), or compatible public media page links — one per line."
      bind:value={inputText}
      aria-label="Social media URLs input"
    ></textarea>

    <div class="row" style="justify-content: space-between; margin-top: 10px; flex-wrap: wrap; gap: 8px;">
      <div class="row" style="gap: 8px; flex-wrap: wrap;">
        <button class="btn" onclick={pasteClipboard}><Icon name="paste" size={14} /> Paste</button>
        <button class="btn btn-ghost" onclick={() => { inputText = ''; previews = []; xLastEnumResult = null; xProgress = null; xModeUserPinned = false; errorMsg = ''; feedback = ''; }}>Clear</button>
        <button class="btn btn-ghost btn-sm" onclick={() => (showXSignInModal = true)} title="Sign in to X via your default browser and import/verify a session">
          <Icon name="lock" size={13} /> Sign in to X{xCookieProfileCount > 0 ? ` (${xCookieProfileCount})` : ''}
        </button>
      </div>
      <div class="row" style="gap: 8px; flex-wrap: wrap;">
        <button class="btn" disabled={resolving || !inputText.trim()} onclick={() => resolveGenericPublicPage(false)} title="Inspect additional compatible public media pages (X links route automatically to X adapter)">
          <Icon name="globe" size={14} /> Media Page
        </button>
        <button class="btn" disabled={resolving || !inputText.trim()} onclick={() => resolveGenericPublicPage(true)} title="Enumerate paginated public media galleries with bounded limits">
          Paginated Gallery
        </button>
        <button class="btn" disabled={resolving || !inputText.trim()} onclick={() => resolveAll(true)}>
          <Icon name="refresh" size={14} /> Refresh
        </button>
        {#if primaryXProfile}
          <button class="btn btn-primary" data-tour="social-resolve-btn" disabled={resolving} onclick={() => enumerateXProfile(false)}>
            <Icon name="search" size={14} /> {resolving ? 'Discovering…' : xDiscoveryMode === 'media_tab_only' ? 'Fetch Media Tab' : 'Fetch All Posts & Reposts'}
          </button>
        {:else}
          <button class="btn btn-primary" data-tour="social-resolve-btn" disabled={resolving || !inputText.trim()} onclick={() => resolveAll(false)}>
            <Icon name="search" size={14} /> {resolving ? 'Resolving…' : 'Resolve Previews'}
          </button>
        {/if}
      </div>
    </div>

    {#if primaryXProfile}
      <div class="panel" data-tour="x-account-modes" style="margin-top: 10px; background: var(--bg-subtle); border-color: var(--accent-border); display: flex; flex-direction: column; gap: 8px;">
        <div class="row" style="justify-content: space-between; flex-wrap: wrap; gap: 8px;">
          <div style="font-weight: 600; font-size: 12.5px;">
            X Account Mode for <span class="mono">@{primaryXProfile.username || primaryXProfile.post_id}</span>
          </div>
          <div class="segmented" role="tablist" aria-label="X discovery mode">
            <button type="button" role="tab" aria-selected={xDiscoveryMode === 'all_posts_and_reposts'} class:active={xDiscoveryMode === 'all_posts_and_reposts'} onclick={() => { xDiscoveryMode = 'all_posts_and_reposts'; xModeUserPinned = true; }}>
              All Posts &amp; Reposts
            </button>
            <button type="button" role="tab" aria-selected={xDiscoveryMode === 'media_tab_only'} class:active={xDiscoveryMode === 'media_tab_only'} onclick={() => { xDiscoveryMode = 'media_tab_only'; xModeUserPinned = true; }}>
              Media Tab Only
            </button>
          </div>
        </div>
        <div class="muted" style="font-size: 11.5px;">
          {#if xDiscoveryMode === 'media_tab_only'}
            Enumerates media from the account's dedicated <code>/media</code> tab only. X's Media tab may omit certain reposts or replies. Profile avatars and banners are never included.
          {:else}
            Enumerates media from original posts, reposted posts, and quotes across the account timeline (within authorized access and your configured cap). Profile avatars and banners are never included.
          {/if}
        </div>
        <div class="row-wrap" style="gap: 12px; align-items: center;">
          <div style="min-width: 150px;">
            <CustomSelect
              value={xMediaFilter}
              ariaLabel="X media filter"
              compact={true}
              options={[
                { value: 'all', label: 'All media' },
                { value: 'images', label: 'Images only' },
                { value: 'videos', label: 'Videos only' },
                { value: 'gifs', label: 'GIFs only' },
              ]}
              onChange={(v) => (xMediaFilter = v as 'all' | 'images' | 'videos' | 'gifs')}
            />
          </div>
          <label class="row" style="gap: 6px; font-size: 12px;" title="Maximum unique media items to fetch in this discovery run (1–10000). Higher limits may take longer or hit provider rate limits.">
            <span>Max items:</span>
            <CustomSelect
              value={['100', '250', '500', '1000', '2500', '5000', '10000'].includes(String(xMaxItemsOverride)) ? String(xMaxItemsOverride) : 'custom'}
              width="102px"
              compact={true}
              ariaLabel="X max items preset"
              options={[
                { value: '100', label: '100' },
                { value: '250', label: '250' },
                { value: '500', label: '500' },
                { value: '1000', label: '1,000' },
                { value: '2500', label: '2,500' },
                { value: '5000', label: '5,000' },
                { value: '10000', label: '10,000' },
                { value: 'custom', label: 'Custom' },
              ]}
              onChange={(v) => { if (v !== 'custom') xMaxItemsOverride = Number(v); }}
            />
            <input
              class="input"
              type="number"
              min="1"
              max="10000"
              style="width: 82px; padding: 3px 6px;"
              bind:value={xMaxItemsOverride}
            />
          </label>
          {#if xDiscoveryMode === 'all_posts_and_reposts'}
            <label class="check-row" style="font-size: 12px;">
              <input type="checkbox" bind:checked={xIncludeReplies} />
              Include replies
            </label>
          {/if}
          <label class="check-row" style="font-size: 12px;">
            <input type="checkbox" bind:checked={xIncludeQuotes} />
            Include quoted post media
          </label>
          {#if resolving && xActiveHandle}
            <button type="button" class="btn btn-danger btn-sm" onclick={() => api.socialCancelXDiscovery(xActiveHandle)}>
              Cancel
            </button>
          {/if}
          {#if !resolving && xLastEnumResult && !xLastEnumResult.exhausted && xLastEnumResult.next_cursor}
            <button type="button" class="btn btn-primary btn-sm" onclick={() => enumerateXProfile(true)}>
              Continue discovery
            </button>
          {/if}
          {#if xCookieProfileCount === 0}
            <span class="badge badge-warn">Sign in to X required for profile enumeration</span>
          {:else}
            <span class="badge badge-ok">{xCookieProfileCount} enabled X profile(s)</span>
          {/if}
        </div>
        {#if xProgress && resolving}
          <div class="muted mono" style="font-size: 11px;">
            {xProgress.message} ({xProgress.pages_fetched} pages · {xProgress.posts_scanned} posts scanned · {xProgress.items_discovered} media found)
          </div>
        {/if}
        {#if xLastEnumResult}
          <div class="row-wrap" style="gap: 8px; align-items: center; font-size: 11.5px;">
            <span class="muted">
              Pages: {xLastEnumResult.pages_fetched ?? 0} · Posts scanned: {xLastEnumResult.posts_scanned ?? 0} · Unique media: {xLastEnumResult.unique_media_count ?? xLastEnumResult.items_discovered ?? 0} · Duplicates skipped: {xLastEnumResult.duplicate_count ?? 0} · Unavailable skipped: {xLastEnumResult.skipped_count ?? 0} · Status: {xLastEnumResult.exhausted ? 'Complete' : (xLastEnumResult.cap_reached ? 'Cap reached (partial)' : 'Partial')}
            </span>
            {#if xLastEnumResult.diagnostics && xLastEnumResult.diagnostics.length > 0}
              <button type="button" class="btn btn-ghost btn-sm" style="padding: 1px 6px;" onclick={() => (xShowDiagnostics = !xShowDiagnostics)}>
                {xShowDiagnostics ? 'Hide diagnostics' : 'Diagnostics'}
              </button>
            {/if}
          </div>
          {#if xShowDiagnostics && xLastEnumResult.diagnostics}
            <div class="mono muted" style="font-size: 10.5px; background: var(--bg-canvas); border: 1px solid var(--border); border-radius: var(--radius-sm); padding: 6px 8px; white-space: pre-wrap;">{xLastEnumResult.diagnostics.join('\n')}</div>
          {/if}
        {/if}
        {#if xLastEnumResult && xLastEnumResult.profile_attempts && xLastEnumResult.profile_attempts.length > 0}
          <div class="muted" style="font-size: 11px;">
            Session attempts: {xLastEnumResult.profile_attempts.map((a) => `${a.label} (${a.outcome})`).join(' → ')}
          </div>
        {/if}
      </div>
    {/if}

    {#if unsupportedUrls.length > 0}
      <div class="muted" style="margin-top: 8px; font-size: 11.5px;">
        Ignored {unsupportedUrls.length} non-Meta link(s) (use Music &amp; Video for Spotify/YouTube, Bulk Import for mixed lists, or Universal Downloader for direct files/webpages).
      </div>
    {/if}
  </section>

  <!-- Live Multi-Select Media Filter Strip & Batch Controls -->
  {#if allDownloadableAssets.length > 0}
    <section class="panel" data-tour="social-batch-bar" style="display: flex; flex-direction: column; gap: 12px;">
      <div class="row-wrap" style="justify-content: space-between; gap: 8px;" role="group" aria-label="Filter discovered media by type">
        <div class="row-wrap" style="gap: 6px;">
          <button
            type="button"
            class="filter-chip"
            class:active={activeCategoryFilters.size === 0}
            aria-pressed={activeCategoryFilters.size === 0}
            onclick={() => toggleCategoryFilter('all')}
          >
            All ({allDownloadableAssets.length})
          </button>
          {#each categoryOptions as opt (opt.category)}
            {@const isAct = activeCategoryFilters.has(opt.category)}
            <button
              type="button"
              class="filter-chip"
              class:active={isAct}
              aria-pressed={isAct}
              onclick={() => toggleCategoryFilter(opt.category)}
            >
              {opt.label} ({opt.count})
            </button>
          {/each}
          {#if resolving}
            <span class="badge badge-warn">Provisional counts (discovering…)</span>
          {/if}
        </div>
        <span class="badge badge-accent">
          Selected ({selectedItems.length}) · Showing ({visibleAssets.length}/{allDownloadableAssets.length})
        </span>
      </div>

      <div class="row" style="justify-content: space-between; flex-wrap: wrap; gap: 8px;">
        <div class="row" style="gap: 6px; flex-wrap: wrap;">
          <label class="check-row" style="font-weight: 500;">
            <input
              type="checkbox"
              bind:this={selectAllCheckEl}
              checked={visibleTriState === 'checked'}
              onchange={(e) => selectVisibleAssets((e.currentTarget as HTMLInputElement).checked)}
              aria-label="Select or deselect all visible media"
            />
            Select Visible ({visibleAssets.length})
          </label>
          <button type="button" class="btn btn-sm" onclick={() => setAllSelection('all')}>Select All</button>
          <button type="button" class="btn btn-sm" onclick={() => setAllSelection('none')}>Deselect All</button>
          <button type="button" class="btn btn-sm" onclick={invertVisibleAssets}>Invert Visible</button>
          {#if !resolving && xLastEnumResult && !xLastEnumResult.exhausted && xLastEnumResult.next_cursor}
            <button type="button" class="btn btn-primary btn-sm" onclick={() => enumerateXProfile(true)}>
              Continue discovery
            </button>
          {/if}
        </div>

        <div class="row" style="gap: 6px; flex-wrap: wrap;">
          <span class="muted" style="font-size: 12px;">Apply settings to all selected:</span>
          <CustomSelect
            value={batchMode}
            width="235px"
            compact={true}
            ariaLabel="Batch format mode"
            options={[
              { value: 'individual', label: 'Use individual item settings' },
              { value: 'original', label: 'Download original files' },
              { value: 'convert', label: 'Apply one format to compatible items' },
            ]}
            onChange={(v) => (batchMode = v as 'individual' | 'original' | 'convert')}
          />
          {#if batchMode === 'convert'}
            <CustomSelect
              value={batchFormat}
              width="140px"
              compact={true}
              ariaLabel="Batch output format"
              options={batchFormatOptions.map((o) => ({ value: o.format, label: o.label }))}
              onChange={(v) => (batchFormat = v)}
            />
          {/if}
          {#if batchMode !== 'individual'}
            <button class="btn btn-sm" onclick={applyBatchSettings}>Apply</button>
          {/if}
        </div>
      </div>

      <!-- 3 separated output strategies -->
      <div style="display: grid; grid-template-columns: repeat(auto-fit, minmax(210px, 1fr)); gap: 8px;">
        <button
          class="btn"
          style="justify-content: flex-start; text-align: left; padding: 10px 12px; height: auto; border-color: {outputStrategy === 'separate' ? 'var(--accent)' : 'var(--border)'}; background: {outputStrategy === 'separate' ? 'var(--accent-soft)' : 'var(--bg-subtle)'};"
          onclick={() => (outputStrategy = 'separate')}
        >
          <div>
            <div style="font-weight: 600;">Download separately</div>
            <div class="muted" style="font-size: 11px;">Each item saved as its own file</div>
          </div>
        </button>

        <button
          class="btn"
          style="justify-content: flex-start; text-align: left; padding: 10px 12px; height: auto; border-color: {outputStrategy === 'zip_package' ? 'var(--accent)' : 'var(--border)'}; background: {outputStrategy === 'zip_package' ? 'var(--accent-soft)' : 'var(--bg-subtle)'};"
          onclick={() => (outputStrategy = 'zip_package')}
        >
          <div>
            <div style="font-weight: 600;">Package together (ZIP)</div>
            <div class="muted" style="font-size: 11px;">Place selected files into one archive</div>
          </div>
        </button>

        <button
          class="btn"
          style="justify-content: flex-start; text-align: left; padding: 10px 12px; height: auto; border-color: {outputStrategy !== 'separate' && outputStrategy !== 'zip_package' ? 'var(--accent)' : 'var(--border)'}; background: {outputStrategy !== 'separate' && outputStrategy !== 'zip_package' ? 'var(--accent-soft)' : 'var(--bg-subtle)'};"
          onclick={() => {
            if (selectedAllVideos && selectedItems.length >= 2) combineSubMode = 'combine_video';
            else combineSubMode = 'combine_pdf';
            outputStrategy = combineSubMode;
          }}
        >
          <div>
            <div style="font-weight: 600;">Combine compatible media</div>
            <div class="muted" style="font-size: 11px;">PDF, contact sheet, GIF, or video concat</div>
          </div>
        </button>
      </div>

      {#if outputStrategy !== 'separate'}
        <div class="row" style="gap: 12px; flex-wrap: wrap; align-items: center; padding-top: 4px;">
          {#if outputStrategy !== 'zip_package'}
            <CustomSelect
              value={combineSubMode}
              width="255px"
              compact={true}
              ariaLabel="Combine media mode"
              options={[
                { value: 'combine_pdf', label: 'Images → PDF', disabled: !selectedAllImages },
                { value: 'combine_contact_sheet', label: 'Images → Contact Sheet (PNG)', disabled: !selectedAllImages },
                { value: 'combine_animated_gif', label: 'Images (2+) → Animated GIF', disabled: !selectedAllImages || selectedItems.length < 2 },
                { value: 'combine_video', label: 'Videos (2+) → Combined MP4 (FFmpeg)', disabled: !selectedAllVideos || selectedItems.length < 2 },
              ]}
              onChange={(v) => {
                combineSubMode = v as 'combine_pdf' | 'combine_contact_sheet' | 'combine_video' | 'combine_animated_gif';
                outputStrategy = combineSubMode;
              }}
            />
            {#if combineSubMode === 'combine_video'}
              <label class="row muted" style="gap: 6px; font-size: 12px;">
                <input type="checkbox" bind:checked={allowReencodeCombine} />
                Allow re-encoding if codecs/dimensions differ
              </label>
            {/if}
          {/if}
          <input class="input" style="max-width: 220px;" placeholder="Package / output name (optional)" bind:value={packageName} />
          <label class="row muted" style="gap: 6px; font-size: 12px;">
            <input type="checkbox" bind:checked={retainIndividuals} />
            Retain individual files
          </label>
        </div>
      {/if}

      <div class="row" style="justify-content: space-between; flex-wrap: wrap; gap: 8px; padding-top: 4px; border-top: 1px solid var(--border);">
        <div class="row" style="gap: 8px; flex: 1; min-width: 260px;">
          <input class="input" style="flex: 1;" bind:value={destDir} readonly />
          <button class="btn" onclick={pickDestDir}><Icon name="folder" size={14} /> Folder</button>
          <label class="row muted" style="gap: 6px; font-size: 12px; white-space: nowrap;">
            <input type="checkbox" bind:checked={saveSidecar} /> Save metadata JSON
          </label>
        </div>
        <div class="row" style="gap: 8px;">
          {#if onSendToDevice}
            <button
              class="btn"
              disabled={selectedItems.length === 0 && !inputText.trim()}
              onclick={() => {
                const seen = new Set<string>();
                const list: TransferQueueItem[] = [];
                for (const it of selectedItems) {
                  const link = it.post.permalink || it.post.original_url;
                  if (/^https?:\/\//i.test(link) && !seen.has(link)) {
                    seen.add(link);
                    list.push({
                      item_id: `soc_${list.length}`,
                      url: link,
                      title: it.post.caption?.slice(0, 120) || it.asset.filename_hint,
                      mode: it.asset.media_type === 'video' ? 'video' : 'auto',
                      output_format: it.asset.original_format || 'original',
                      client_category_hint: 'social',
                    });
                  }
                }
                if (list.length === 0) {
                  for (const u of inputText.split(/\r?\n/).map((l) => l.trim()).filter((l) => /^https?:\/\//i.test(l))) {
                    list.push({ item_id: `soc_${list.length}`, url: u, mode: 'auto', client_category_hint: 'social' });
                  }
                }
                onSendToDevice?.(list, 'Social Media');
              }}
            >
              <Icon name="devices" size={14} /> Send to Device
            </button>
          {/if}
          <button
            class="btn"
            disabled={queueing || allDownloadableAssets.length === 0}
            onclick={() => enqueueSelection(undefined, true)}
          >
            <Icon name="download" size={14} />
            Download All ({allDownloadableAssets.length})
          </button>
          <button
            class="btn btn-primary"
            disabled={queueing || selectedItems.length === 0}
            onclick={() => enqueueSelection()}
          >
            <Icon name="download" size={14} />
            {queueing ? 'Queueing…' : `Download Selected (${selectedItems.length})`}
          </button>
        </div>
      </div>
    </section>
  {/if}

  <!-- Unified Post Previews -->
  {#each previews as post (postKey(post))}
    {@const rState = effectiveState(post)}
    <section class="panel" style="display: flex; flex-direction: column; gap: 12px;">
      <div class="row" style="justify-content: space-between; align-items: flex-start; gap: 12px; flex-wrap: wrap;">
        <div class="row" style="gap: 10px; align-items: center; min-width: 0; flex: 1;">
          {#if post.profile_image_url}
            <img
              src={post.profile_image_url}
              alt=""
              style="width: 38px; height: 38px; border-radius: 50%; object-fit: cover; border: 1px solid var(--border);"
            />
          {:else}
            <div style="width: 38px; height: 38px; border-radius: 50%; background: var(--accent-soft); color: var(--accent); display: grid; place-items: center; font-weight: 700; font-size: 14px; flex-shrink: 0;">
              {(post.username || post.author_name || platformLabel(post.platform)).slice(0, 1).toUpperCase()}
            </div>
          {/if}
          <div style="min-width: 0;">
            <div class="row" style="gap: 6px; flex-wrap: wrap;">
              <strong style="font-size: 14px;">{post.author_name || post.username || platformLabel(post.platform)}</strong>
              {#if post.username}
                <span class="muted" style="font-size: 12.5px;">@{post.username}</span>
              {/if}
              <span class="badge badge-accent">{platformLabel(post.platform)}</span>
              <span class="badge badge-info">{post.content_type}</span>
              <span class="badge {resolutionStateClass(rState)}">{resolutionStateLabel(rState)}</span>
              <span class="badge" style="background: var(--bg-subtle);">{methodBadge(post.resolution_method)}</span>
              {#if post.assets.length > 0}
                {@const grp = computeGroupCounts(post, activeCategoryFilters, (k) => Boolean(assetStates[k]?.selected))}
                <span class="muted" style="font-size: 12px;">{grp.visible}/{grp.total} shown · {grp.selected} selected</span>
              {/if}
              {#if post.published_at}
                <span class="muted" style="font-size: 11.5px;">{post.published_at.slice(0, 10)}</span>
              {/if}
            </div>
            <div class="muted mono" style="font-size: 11px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 680px;">
              {post.permalink}
            </div>
          </div>
        </div>

        <div class="row" style="gap: 6px;">
          <button class="btn btn-sm" onclick={() => api.openExternalUrl(post.permalink)}>
            <Icon name="external" size={13} /> Open
          </button>
          <button class="btn btn-sm" onclick={() => resolveAll(true, post.permalink)}>
            <Icon name="refresh" size={13} /> Retry
          </button>
        </div>
      </div>

      {#if post.caption}
        <div style="font-size: 13px; line-height: 1.45; color: var(--text-secondary);">
          {#if post.caption.length > 260 && !activeCaptionPostKeys.has(postKey(post))}
            {post.caption.slice(0, 260)}…
            <button class="btn btn-ghost btn-sm" style="padding: 0 4px;" onclick={() => toggleCaption(postKey(post))}>Show more</button>
          {:else}
            {post.caption}
            {#if post.caption.length > 260}
              <button class="btn btn-ghost btn-sm" style="padding: 0 4px;" onclick={() => toggleCaption(postKey(post))}>Show less</button>
            {/if}
          {/if}
        </div>
      {/if}

      {#if post.warnings.length > 0}
        <div class="notice notice-warn" style="font-size: 12px;">
          {#each post.warnings as w, wi (wi)}
            <div>• {w}</div>
          {/each}
        </div>
      {/if}

      <!-- Browser verification required (genuine CAPTCHA / checkpoint challenge) -->
      {#if rState === 'awaiting_verification' || post.error_kind === 'challenge_or_anti_bot'}
        {@const vRes = verifyResultsByUrl[post.permalink]}
        {@const pk = postKey(post)}
        <div class="notice notice-warn" style="display: flex; flex-direction: column; gap: 10px;">
          <div class="row" style="gap: 6px; font-weight: 600;">
            <Icon name="shield" size={14} /> {platformLabel(post.platform)} requires browser verification
          </div>
          <div style="font-size: 12.5px;">
            {post.error_message || `${platformLabel(post.platform)} has temporarily restricted automated access to this post. Open it in your browser and complete any verification requested by ${platformLabel(post.platform)}. You can then retry using your own authorized session.`}
          </div>
          <div style="border-top: 1px solid var(--border); padding-top: 8px; display: flex; flex-direction: column; gap: 8px;">
            <div style="font-weight: 600; font-size: 12.5px;">Having trouble downloading this post?</div>
            <div class="muted" style="font-size: 12px;">
              IMD can use your existing {platformLabel(post.platform)} browser session — no password required. Recommended: export <strong>Netscape</strong> <code>cookies.txt</code> via <code>Get cookies.txt LOCALLY</code>.
            </div>
            <div class="row" style="gap: 8px; flex-wrap: wrap;">
              <button class="btn btn-primary btn-sm" onclick={() => importNetscapeForSocial(post.platform)}>
                <Icon name="upload" size={13} /> Import cookies.txt
              </button>
              <button class="btn btn-sm" onclick={() => openBrowserImport(post.platform)}>
                <Icon name="globe" size={13} /> Import from Browser
              </button>
              <button class="btn btn-sm" onclick={() => api.openExternalUrl(post.permalink)}>
                <Icon name="external" size={13} /> Open in Browser
              </button>
              {#if socialCookieProfileValid}
                <button
                  class="btn btn-sm"
                  disabled={verifyingPostUrl === post.permalink}
                  onclick={() => verifySessionAgainstPost(post)}
                >
                  <Icon name="check" size={13} />
                  {verifyingPostUrl === post.permalink ? 'Verifying…' : 'Verify Session'}
                </button>
              {/if}
              {#if authorizedSessionReady}
                <button
                  class="btn btn-primary btn-sm"
                  disabled={retryingSessionUrl === post.permalink}
                  onclick={() => retryWithAuthorizedSession(post.permalink)}
                >
                  <Icon name="refresh" size={13} />
                  {retryingSessionUrl === post.permalink ? 'Retrying…' : 'Retry with Authorized Session'}
                </button>
              {/if}
              <button class="btn btn-ghost btn-sm" onclick={() => togglePostTutorial(pk)}>
                {activeTutorialPostKeys.has(pk) ? 'Hide Guide' : 'How to import your Instagram session'}
              </button>
              <button class="btn btn-ghost btn-sm" onclick={() => dismissPreview(post)}>
                Cancel
              </button>
            </div>
            {#if socialCookieProfileValid && !settings.social_auth_enabled}
              <label class="row" style="gap: 6px; font-size: 12px; cursor: pointer;">
                <input
                  type="checkbox"
                  checked={settings.social_auth_enabled}
                  onchange={(e) => toggleAuthenticatedFallback((e.currentTarget as HTMLInputElement).checked)}
                />
                <span>Enable optional authenticated fallback to use <strong>Retry with Authorized Session</strong></span>
              </label>
            {/if}
            {#if vRes}
              <div class="muted" style="font-size: 12px;">
                <strong>{vRes.label}:</strong> {vRes.message}
              </div>
            {/if}
            {#if activeTutorialPostKeys.has(pk)}
              <div style="margin-top: 4px; background: var(--bg-surface); border: 1px solid var(--border); border-radius: var(--radius-md); padding: 12px;">
                <InstagramCookieTutorial
                  compact={true}
                  onImportNetscape={() => importNetscapeForSocial(post.platform)}
                  onImportBrowser={() => openBrowserImport(post.platform)}
                  onOpenSettingsAuth={() => onOpenSettings('social')}
                />
              </div>
            {/if}
          </div>
        </div>
        {#if post.thumbnail_url && post.assets.length === 0}
          <div style="display: flex; align-items: center; gap: 12px; padding: 8px; border: 1px dashed var(--border); border-radius: var(--radius-md); background: var(--bg-subtle);">
            <img
              src={post.thumbnail_url}
              alt="Preview thumbnail only"
              style="width: 96px; height: 96px; object-fit: cover; border-radius: var(--radius-sm); flex-shrink: 0;"
              loading="lazy"
            />
            <div class="muted" style="font-size: 12px; line-height: 1.45;">
              <strong style="color: var(--text);">Preview only · Thumbnail</strong><br />
              This image is a public preview thumbnail, not the original downloadable media file.
            </div>
          </div>
        {/if}
      <!-- Genuine auth walls / audience-restricted / private content -->
      {:else if post.status === 'awaiting_authorization' || rState === 'login_required'}
        {@const vRes = verifyResultsByUrl[post.permalink]}
        {@const pk = postKey(post)}
        <div class="notice notice-warn" style="display: flex; flex-direction: column; gap: 10px;">
          <div class="row" style="gap: 6px; font-weight: 600;">
            <Icon name="lock" size={14} /> Awaiting authorization for {platformLabel(post.platform)}
          </div>
          <div style="font-size: 12.5px;">
            {post.error_message || `Open ${platformLabel(post.platform)}, sign in using your own account, import your session in Settings → Social Media, and retry.`}
          </div>
          <div style="border-top: 1px solid var(--border); padding-top: 8px; display: flex; flex-direction: column; gap: 8px;">
            <div style="font-weight: 600; font-size: 12.5px;">Having trouble downloading this post?</div>
            <div class="muted" style="font-size: 12px;">
              IMD can use your existing {platformLabel(post.platform)} browser session — no password required. Recommended: export <strong>Netscape</strong> <code>cookies.txt</code> via <code>Get cookies.txt LOCALLY</code>.
            </div>
            <div class="row" style="gap: 8px; flex-wrap: wrap;">
              <button class="btn btn-primary btn-sm" onclick={() => importNetscapeForSocial(post.platform)}>
                <Icon name="upload" size={13} /> Import cookies.txt
              </button>
              <button class="btn btn-sm" onclick={() => openBrowserImport(post.platform)}>
                <Icon name="globe" size={13} /> Import from Browser
              </button>
              <button class="btn btn-sm" onclick={() => api.openExternalUrl(post.permalink)}>
                <Icon name="external" size={13} /> Open in Browser
              </button>
              <button class="btn btn-sm" onclick={() => api.openExternalUrl(loginUrl(post.platform))}>
                <Icon name="external" size={13} /> {platformLabel(post.platform)} Login
              </button>
              {#if socialCookieProfileValid}
                <button
                  class="btn btn-sm"
                  disabled={verifyingPostUrl === post.permalink}
                  onclick={() => verifySessionAgainstPost(post)}
                >
                  <Icon name="check" size={13} />
                  {verifyingPostUrl === post.permalink ? 'Verifying…' : 'Verify Session'}
                </button>
              {/if}
              {#if authorizedSessionReady}
                <button
                  class="btn btn-primary btn-sm"
                  disabled={retryingSessionUrl === post.permalink}
                  onclick={() => retryWithAuthorizedSession(post.permalink)}
                >
                  <Icon name="refresh" size={13} />
                  {retryingSessionUrl === post.permalink ? 'Retrying…' : 'Retry with Authorized Session'}
                </button>
              {:else}
                <button class="btn btn-sm" onclick={() => resolveAll(true, post.permalink)}>
                  <Icon name="refresh" size={13} /> Retry
                </button>
              {/if}
              <button class="btn btn-ghost btn-sm" onclick={() => togglePostTutorial(pk)}>
                {activeTutorialPostKeys.has(pk) ? 'Hide Guide' : 'How to import your Instagram session'}
              </button>
            </div>
            {#if socialCookieProfileValid && !settings.social_auth_enabled}
              <label class="row" style="gap: 6px; font-size: 12px; cursor: pointer;">
                <input
                  type="checkbox"
                  checked={settings.social_auth_enabled}
                  onchange={(e) => toggleAuthenticatedFallback((e.currentTarget as HTMLInputElement).checked)}
                />
                <span>Enable optional authenticated fallback to use <strong>Retry with Authorized Session</strong></span>
              </label>
            {/if}
            {#if vRes}
              <div class="muted" style="font-size: 12px;">
                <strong>{vRes.label}:</strong> {vRes.message}
              </div>
            {/if}
            {#if activeTutorialPostKeys.has(pk)}
              <div style="margin-top: 4px; background: var(--bg-surface); border: 1px solid var(--border); border-radius: var(--radius-md); padding: 12px;">
                <InstagramCookieTutorial
                  compact={true}
                  onImportNetscape={() => importNetscapeForSocial(post.platform)}
                  onImportBrowser={() => openBrowserImport(post.platform)}
                  onOpenSettingsAuth={() => onOpenSettings('social')}
                />
              </div>
            {/if}
          </div>
        </div>
        {#if post.thumbnail_url && post.assets.length === 0}
          <div style="display: flex; align-items: center; gap: 12px; padding: 8px; border: 1px dashed var(--border); border-radius: var(--radius-md); background: var(--bg-subtle);">
            <img
              src={post.thumbnail_url}
              alt="Preview thumbnail only"
              style="width: 96px; height: 96px; object-fit: cover; border-radius: var(--radius-sm); flex-shrink: 0;"
              loading="lazy"
            />
            <div class="muted" style="font-size: 12px; line-height: 1.45;">
              <strong style="color: var(--text);">Preview only · Thumbnail</strong><br />
              This image is a public preview thumbnail, not the original downloadable media file.
            </div>
          </div>
        {/if}
      {:else if rState === 'rate_limited' || post.error_kind === 'rate_limited'}
        <div class="notice notice-warn" style="font-size: 12.5px;">
          <strong>Rate limited:</strong> {post.error_message || `${platformLabel(post.platform)} temporarily rate-limited requests (HTTP 429). Wait before retrying — login is not required.`}
        </div>
      {:else if post.error_message && !post.media_downloadable}
        <div class="notice {rState === 'preview_only' ? 'notice-warn' : 'notice-err'}" style="font-size: 12.5px;">
          <strong>{resolutionStateLabel(rState)}:</strong> {post.error_message}
        </div>
        {#if post.thumbnail_url && post.assets.length === 0}
          <div style="display: flex; align-items: center; gap: 12px; padding: 8px; border: 1px dashed var(--border); border-radius: var(--radius-md); background: var(--bg-subtle);">
            <img
              src={post.thumbnail_url}
              alt="Preview thumbnail only"
              style="width: 96px; height: 96px; object-fit: cover; border-radius: var(--radius-sm); flex-shrink: 0;"
              loading="lazy"
            />
            <div class="muted" style="font-size: 12px; line-height: 1.45;">
              <strong style="color: var(--text);">Preview thumbnail only</strong><br />
              This image is a public preview thumbnail, not the original downloadable media file.
            </div>
          </div>
        {/if}
      {/if}

      <!-- Responsive Gallery Grid -->
      {#if post.assets.length > 0}
        <div style="display: grid; grid-template-columns: repeat(auto-fill, minmax(225px, 1fr)); gap: 10px;">
          {#each post.assets.filter((a) => !a.downloadable || a.is_poster_only || activeCategoryFilters.size === 0 || activeCategoryFilters.has(classifySocialAssetCategory(a))) as asset (assetKey(post, asset))}
            {@const key = assetKey(post, asset)}
            {@const st = assetStates[key] ?? defaultAssetState(asset)}
            {@const caps = validOutputsCache[asset.original_format.toLowerCase()] || []}
            {@const canSelect = asset.downloadable && !asset.is_poster_only}
            <div class="media-select-card" class:selected={st.selected && canSelect}>
              <div style="position: relative; background: var(--bg-canvas); aspect-ratio: 4 / 3; overflow: hidden; display: grid; place-items: center;">
                <button
                  type="button"
                  style="all: unset; cursor: {canSelect ? 'pointer' : 'default'}; width: 100%; height: 100%; display: grid; place-items: center;"
                  title={canSelect ? 'Click card to toggle selection' : 'Not downloadable'}
                  aria-label={`${canSelect ? (st.selected ? 'Deselect' : 'Select') : 'Unavailable'} ${asset.media_type} #${asset.index}`}
                  aria-pressed={canSelect ? st.selected : undefined}
                  onclick={() => { if (canSelect) updateAssetState(key, { selected: !st.selected }, asset); }}
                >
                  {#if asset.thumbnail_url}
                    <img
                      src={asset.thumbnail_url}
                      alt={`${asset.media_type} #${asset.index}`}
                      style="width: 100%; height: 100%; object-fit: cover;"
                      loading="lazy"
                    />
                  {:else}
                    <Icon name={asset.media_type === 'video' ? 'video' : 'image'} size={28} />
                  {/if}
                </button>
                <div style="position: absolute; top: 6px; left: 6px; display: flex; gap: 4px; align-items: center;">
                  <label class="card-check-target" title="Toggle selection">
                    <input
                      type="checkbox"
                      class="row-check"
                      checked={st.selected && canSelect}
                      disabled={!canSelect}
                      onclick={(e) => e.stopPropagation()}
                      onchange={(e) => updateAssetState(key, { selected: (e.currentTarget as HTMLInputElement).checked }, asset)}
                      aria-label={`Select ${asset.media_type} #${asset.index}`}
                    />
                  </label>
                  <span class="badge" style="background: rgba(0,0,0,0.65); color: #fff;">#{asset.index}</span>
                </div>
                <div style="position: absolute; top: 6px; right: 6px; display: flex; gap: 4px;">
                  {#if asset.source_relation && asset.source_relation !== 'original'}
                    <span class="badge" style="background: rgba(0,0,0,0.65); color: #fff; text-transform: uppercase;">
                      {asset.source_relation}
                    </span>
                  {/if}
                  <button
                    type="button"
                    class="badge"
                    style="background: rgba(0,0,0,0.72); color: #fff; border: 1px solid rgba(255,255,255,0.28); cursor: zoom-in;"
                    title="Open larger preview (does not toggle selection or download)"
                    aria-label={`Preview ${asset.media_type} #${asset.index}`}
                    onclick={(e) => { e.stopPropagation(); openLightbox(key); }}
                  >
                    Preview
                  </button>
                  <span class="badge" style="background: rgba(0,0,0,0.65); color: #fff;">
                    {(asset.media_kind || asset.media_type).toUpperCase()}
                  </span>
                </div>
                {#if asset.duration_seconds}
                  <span class="badge" style="position: absolute; bottom: 6px; right: 6px; background: rgba(0,0,0,0.72); color: #fff;">
                    {formatDuration(asset.duration_seconds)}
                  </span>
                {/if}
              </div>

              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div
                class="media-select-card-body"
                style="padding: 8px; display: flex; flex-direction: column; gap: 6px; font-size: 12px;"
                onclick={(e) => {
                  const target = e.target as HTMLElement | null;
                  if (target?.closest('button, input, select, .custom-select')) return;
                  if (canSelect) updateAssetState(key, { selected: !st.selected }, asset);
                }}
              >
                <div class="row" style="justify-content: space-between; gap: 4px;">
                  <span class="mono muted">
                    {asset.original_format.toUpperCase()}
                    {#if asset.validated} · OK{/if}
                  </span>
                  <span class="muted">
                    {asset.resolution_label || (asset.width && asset.height ? `${asset.width}×${asset.height}` : '')}
                    {#if asset.filesize_bytes} · {formatBytes(asset.filesize_bytes)}{/if}
                  </span>
                </div>
                {#if !asset.downloadable && asset.unavailable_reason}
                  <div style="color: var(--err); font-size: 11px;">{asset.unavailable_reason}</div>
                {/if}

                {#if asset.variants.length > 1}
                  <CustomSelect
                    value={st.variantId}
                    width="100%"
                    compact={true}
                    ariaLabel="Media quality variant"
                    options={asset.variants.map((v) => ({
                      value: v.variant_id,
                      label: `${v.label}${v.filesize_bytes ? ` · ${formatBytes(v.filesize_bytes)}` : ''}`,
                    }))}
                    onChange={(v) => updateAssetState(key, { variantId: v }, asset)}
                  />
                {/if}

                <div class="row" style="gap: 4px;">
                  <CustomSelect
                    value={st.targetFormat}
                    flex="1"
                    compact={true}
                    ariaLabel="Target output format"
                    options={[
                      { value: 'original', label: `Original (${asset.original_format.toUpperCase()})` },
                      ...caps.map((cap) => ({ value: cap.output_format, label: `→ ${cap.output_display_name}` })),
                    ]}
                    onChange={(v) => updateAssetState(key, { targetFormat: v, customOverride: true }, asset)}
                  />
                  <button
                    class="btn btn-sm"
                    style="padding: 4px 6px;"
                    title="Item options"
                    onclick={() => updateAssetState(key, { expandedOptions: !st.expandedOptions }, asset)}
                  >
                    <Icon name="settings" size={12} />
                  </button>
                  {#if asset.downloadable && !asset.is_poster_only}
                    <button
                      class="btn btn-primary btn-sm"
                      style="padding: 4px 8px;"
                      title="Download this item only"
                      disabled={queueing}
                      onclick={() => enqueueSelection({ post, asset, key })}
                    >
                      <Icon name="download" size={12} />
                    </button>
                  {/if}
                </div>

                {#if st.expandedOptions && st.targetFormat !== 'original'}
                  <div style="border-top: 1px solid var(--border); padding-top: 6px; display: flex; flex-direction: column; gap: 5px; font-size: 11.5px;">
                    {#if asset.media_type === 'image'}
                      {@const losslessFmt = isLosslessImageFormat(st.targetFormat)}
                      <label class="row" style="justify-content: space-between;">
                        <span>Quality ({losslessFmt ? 'Lossless' : st.imageQuality})</span>
                        <input
                          type="range"
                          min="20"
                          max="100"
                          disabled={losslessFmt}
                          value={st.imageQuality}
                          oninput={(e) => updateAssetState(key, { imageQuality: Number((e.currentTarget as HTMLInputElement).value), customOverride: true }, asset)}
                        />
                      </label>
                      <div class="row" style="gap: 4px;">
                        <input
                          class="input"
                          type="number"
                          placeholder="Max W"
                          style="width: 50%; padding: 3px 6px;"
                          value={st.imageWidth ?? ''}
                          oninput={(e) => {
                            const v = (e.currentTarget as HTMLInputElement).value;
                            updateAssetState(key, { imageWidth: v ? Number(v) : null, customOverride: true }, asset);
                          }}
                        />
                        <input
                          class="input"
                          type="number"
                          placeholder="Max H"
                          style="width: 50%; padding: 3px 6px;"
                          value={st.imageHeight ?? ''}
                          oninput={(e) => {
                            const v = (e.currentTarget as HTMLInputElement).value;
                            updateAssetState(key, { imageHeight: v ? Number(v) : null, customOverride: true }, asset);
                          }}
                        />
                      </div>
                      {#if st.targetFormat === 'jpg' || st.targetFormat === 'bmp'}
                        <label class="row" style="justify-content: space-between;">
                          <span>Background</span>
                          <input
                            type="color"
                            value={st.backgroundColor}
                            oninput={(e) => updateAssetState(key, { backgroundColor: (e.currentTarget as HTMLInputElement).value, customOverride: true }, asset)}
                          />
                        </label>
                      {/if}
                    {:else}
                      <div class="row" style="justify-content: space-between; gap: 6px;">
                        <span>Video codec</span>
                        <CustomSelect
                          value={st.videoCodec}
                          width="126px"
                          compact={true}
                          ariaLabel="Video codec"
                          options={[
                            { value: 'auto', label: 'Auto' },
                            { value: 'copy', label: 'Copy (lossless)' },
                            { value: 'h264', label: 'H.264' },
                            { value: 'h265', label: 'H.265' },
                            { value: 'vp9', label: 'VP9' },
                            { value: 'av1', label: 'AV1' },
                          ]}
                          onChange={(v) => updateAssetState(key, { videoCodec: v, customOverride: true }, asset)}
                        />
                      </div>
                      <div class="row" style="justify-content: space-between; gap: 6px;">
                        <span>Audio</span>
                        <CustomSelect
                          value={st.audioCodec}
                          width="126px"
                          compact={true}
                          ariaLabel="Audio codec"
                          options={[
                            { value: 'auto', label: 'Keep / Auto' },
                            { value: 'copy', label: 'Copy' },
                            { value: 'aac', label: 'AAC' },
                            { value: 'opus', label: 'Opus' },
                            { value: 'mp3', label: 'MP3' },
                            { value: 'none', label: 'Mute / Strip' },
                          ]}
                          onChange={(v) => updateAssetState(key, { audioCodec: v, customOverride: true }, asset)}
                        />
                      </div>
                      <div class="row" style="justify-content: space-between; gap: 6px;">
                        <span>Resolution</span>
                        <CustomSelect
                          value={st.videoResolution}
                          width="126px"
                          compact={true}
                          ariaLabel="Video resolution"
                          options={[
                            { value: 'original', label: 'Original' },
                            { value: '1080', label: '1080p max' },
                            { value: '720', label: '720p max' },
                            { value: '480', label: '480p max' },
                          ]}
                          onChange={(v) => updateAssetState(key, { videoResolution: v, customOverride: true }, asset)}
                        />
                      </div>
                      <label class="row" style="justify-content: space-between;">
                        <span>CRF ({st.videoCrf})</span>
                        <input
                          type="range"
                          min="15"
                          max="38"
                          value={st.videoCrf}
                          oninput={(e) => updateAssetState(key, { videoCrf: Number((e.currentTarget as HTMLInputElement).value), customOverride: true }, asset)}
                        />
                      </label>
                    {/if}
                  </div>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>
  {/each}

  <!-- Combined Batches & Centralized Queue -->
  <section class="panel" data-tour="social-queue-section">
    <div class="section-head">
      <div>
        <h3 class="section-title">Social Download Queue</h3>
        <p class="muted" style="margin: 2px 0 0;">Uses the shared scheduler with automatic URL refresh on expiry and per-item failure isolation.</p>
      </div>
      <div class="row" style="gap: 6px;">
        <button class="btn btn-sm" onclick={clearHistory}>Clear Finished</button>
      </div>
    </div>

    {#if batches.length > 0}
      <div style="margin-bottom: 12px; display: flex; flex-direction: column; gap: 6px;">
        {#each batches as b (b.batch_id)}
          <div style="border: 1px solid var(--border); border-radius: var(--radius-md); padding: 8px 10px; background: var(--bg-subtle); display: flex; justify-content: space-between; align-items: center; gap: 10px; flex-wrap: wrap;">
            <div>
              <div class="row" style="gap: 6px;">
                <strong>{b.package_name}</strong>
                <span class="badge badge-accent">{strategyLabel(b.strategy)}</span>
                <span class="badge {jobStatusBadge(b.status)}">{jobStatusLabel(b.status)}</span>
              </div>
              {#if b.error_message}
                <div style="color: var(--err); font-size: 11.5px;">{b.error_message}</div>
              {/if}
              {#if b.warnings.length > 0}
                <div class="muted" style="font-size: 11px;">{b.warnings.join(' · ')}</div>
              {/if}
            </div>
            {#if b.combined_output_path}
              <button class="btn btn-sm" onclick={() => api.openFolder(b.combined_output_path!)}>
                <Icon name="folder" size={13} /> Open Output
              </button>
            {/if}
          </div>
        {/each}
      </div>
    {/if}

    {#if jobs.length === 0}
      <div class="muted" style="padding: 12px 0;">No social downloads queued yet. Paste a public Instagram, Threads, Facebook, or X URL above to preview.</div>
    {:else}
      <div class="table-wrap">
        <table class="data-table">
          <thead>
            <tr>
              <th>Platform</th>
              <th>Item</th>
              <th>Format</th>
              <th>Status</th>
              <th>Progress</th>
              <th>Actions</th>
            </tr>
          </thead>
          <tbody>
            {#each jobs as j (j.job_id)}
              <tr>
                <td><span class="badge badge-accent">{platformLabel(j.platform)}</span></td>
                <td class="cell-truncate" style="max-width: 240px;" title={j.permalink}>
                  <strong>{j.author_label}</strong> #{j.asset_index} ({j.media_type})
                  {#if j.error_message}
                    <div style="color: var(--err); font-size: 11px; white-space: normal;">{j.error_message}</div>
                  {/if}
                </td>
                <td class="mono" style="font-size: 11.5px;">
                  {j.original_format.toUpperCase()}{j.target_format !== 'original' ? ` → ${j.target_format.toUpperCase()}` : ''}
                </td>
                <td><span class="badge {jobStatusBadge(j.status)}">{jobStatusLabel(j.status)}</span></td>
                <td style="min-width: 110px;">
                  <div style="font-size: 11.5px;">
                    {Math.round(j.progress_percent)}%
                    {#if j.speed_text} · <span class="muted">{j.speed_text}</span>{/if}
                  </div>
                </td>
                <td>
                  <div class="row" style="gap: 4px;">
                    {#if j.output_path}
                      <button class="btn btn-sm" onclick={() => api.openFolder(j.output_path!)} title="Open folder">
                        <Icon name="folder" size={12} />
                      </button>
                    {/if}
                    {#if j.status === 'failed' || j.status === 'paused' || j.status === 'cancelled' || j.status === 'awaiting_authorization'}
                      <button class="btn btn-sm" onclick={async () => { await api.socialRetryJob(j.job_id); onRefresh(); }}>Retry</button>
                    {:else if j.status !== 'completed'}
                      <button class="btn btn-danger btn-sm" onclick={async () => { await api.socialCancelJob(j.job_id); onRefresh(); }}>Cancel</button>
                    {/if}
                  </div>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </section>
</div>

{#if showTutorialModal}
  <div class="modal-backdrop" role="dialog" aria-modal="true" aria-label="How to import your Instagram session">
    <div class="modal" style="width: min(720px, 100%); max-height: 90vh; display: flex; flex-direction: column;">
      <div class="modal-header">
        <h2>How to import your Instagram session</h2>
        <button class="btn btn-ghost btn-sm" onclick={() => (showTutorialModal = false)} aria-label="Close">
          <Icon name="x" size={14} />
        </button>
      </div>
      <div class="modal-body" style="overflow-y: auto;">
        <InstagramCookieTutorial
          onImportNetscape={() => importNetscapeForSocial('instagram')}
          onImportBrowser={() => openBrowserImport('instagram')}
          onOpenSettingsAuth={() => {
            showTutorialModal = false;
            onOpenSettings('social');
          }}
        />
      </div>
      <div class="modal-footer">
        <button class="btn" onclick={() => (showTutorialModal = false)}>Close</button>
      </div>
    </div>
  </div>
{/if}

{#if showBrowserImportModal}
  <BrowserCookieImportModal
    initialScopes={browserImportScopes}
    onImported={handleBrowserImported}
    onFallbackToNetscape={() => {
      const target = browserImportScopes[0];
      showBrowserImportModal = false;
      importNetscapeForSocial(target === 'pixiv' ? undefined : target);
    }}
    onClose={() => (showBrowserImportModal = false)}
  />
{/if}

<svelte:window onkeydown={handleLightboxKeydown} />

{#if lightboxItem}
  {@const lb = lightboxItem}
  {@const lbSrc = lb.asset.media_url || lb.asset.thumbnail_url || ''}
  <div
    class="modal-backdrop"
    role="dialog"
    aria-modal="true"
    aria-label="Media preview lightbox"
    onclick={(e) => { if (e.target === e.currentTarget) closeLightbox(); }}
  >
    <div class="modal" style="width: min(960px, 95vw); max-height: 92vh; display: flex; flex-direction: column;">
      <div class="modal-header" style="gap: 10px;">
        <div style="min-width: 0;">
          <strong style="font-size: 14px;">
            {lb.post.username ? `@${lb.post.username}` : platformLabel(lb.post.platform)} · {(lb.asset.media_kind || lb.asset.media_type).toUpperCase()} ({(lightboxIndex ?? 0) + 1} / {visibleAssets.length})
          </strong>
          <div class="muted mono" style="font-size: 11px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">
            {lb.asset.post_permalink || lb.post.permalink}
          </div>
        </div>
        <div class="row" style="gap: 6px; flex-shrink: 0;">
          {#if lb.asset.media_type === 'image'}
            <button type="button" class="btn btn-sm" onclick={() => (lightboxZoom = !lightboxZoom)}>
              {lightboxZoom ? 'Fit' : 'Zoom'}
            </button>
          {/if}
          <button
            type="button"
            class="btn btn-primary btn-sm"
            disabled={queueing || !lb.asset.downloadable}
            onclick={() => enqueueSelection(lb)}
          >
            <Icon name="download" size={13} /> Download
          </button>
          <button type="button" class="btn btn-ghost btn-sm" aria-label="Close preview" onclick={closeLightbox}>
            <Icon name="x" size={14} />
          </button>
        </div>
      </div>
      <div
        class="modal-body"
        style="display: grid; place-items: center; overflow: auto; background: rgba(0,0,0,0.65); min-height: 320px; max-height: 70vh; padding: 12px;"
      >
        {#if lb.asset.media_type === 'video' && lb.asset.media_url}
          <video
            bind:this={lightboxVideoEl}
            src={lb.asset.media_url}
            poster={lb.asset.thumbnail_url || undefined}
            controls
            playsinline
            style="max-width: 100%; max-height: 66vh; border-radius: var(--radius-sm);"
          ></video>
        {:else if lbSrc}
          <img
            src={lbSrc}
            alt={`Preview of ${lb.asset.media_type} #${lb.asset.index}`}
            style="max-width: {lightboxZoom ? 'none' : '100%'}; max-height: {lightboxZoom ? 'none' : '66vh'}; width: {lightboxZoom ? 'auto' : 'auto'}; object-fit: contain; cursor: {lightboxZoom ? 'zoom-out' : 'zoom-in'}; border-radius: var(--radius-sm);"
            onclick={() => (lightboxZoom = !lightboxZoom)}
          />
        {:else}
          <div class="muted">Preview image is not available for this item.</div>
        {/if}
      </div>
      <div class="modal-footer" style="justify-content: space-between; align-items: center;">
        <button type="button" class="btn btn-sm" disabled={visibleAssets.length <= 1} onclick={() => stepLightbox(-1)}>
          ← Previous
        </button>
        <span class="muted" style="font-size: 11.5px;">
          {lb.asset.resolution_label || ''} {lb.asset.source_relation ? `· ${lb.asset.source_relation}` : ''}
        </span>
        <button type="button" class="btn btn-sm" disabled={visibleAssets.length <= 1} onclick={() => stepLightbox(1)}>
          Next →
        </button>
      </div>
    </div>
  </div>
{/if}

<XSignInModal
  open={showXSignInModal}
  onClose={() => (showXSignInModal = false)}
  onImported={async (prof) => {
    await persistSocialCookieProfile(prof);
    feedback = `Imported X session profile "${prof.label}" (${prof.cookie_count} cookie(s), enabled automatically).`;
  }}
  onOpenBrowserImport={() => openBrowserImport('x')}
/>
