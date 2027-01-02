<script lang="ts">
  import Icon from './Icon.svelte';
  import { dialogFocusTrap } from '../lib/a11y';
  import type { HardwareProfileRecommendation, ResourceProfileId } from '../lib/types';

  interface Props {
    recommendation: HardwareProfileRecommendation | null;
    isUpgrade: boolean;
    onApply: (profile: ResourceProfileId) => void;
    onSkip: () => void;
  }

  let { recommendation, isUpgrade, onApply, onSkip }: Props = $props();

  let selected = $state<ResourceProfileId>('balanced');

  $effect(() => {
    if (recommendation?.recommended_profile) {
      selected = recommendation.recommended_profile;
    }
  });
</script>

<div
  class="modal-backdrop"
  role="dialog"
  aria-modal="true"
  aria-labelledby="resource-profile-modal-title"
  use:dialogFocusTrap={{ onClose: onSkip }}
>
  <div class="modal" style="width: min(620px, 100%);">
    <div class="modal-header">
      <div>
        <h2 id="resource-profile-modal-title" style="margin: 0;">
          {isUpgrade ? 'New in v7.1.0: Choose Your Resource Profile' : 'Choose Your Resource Profile'}
        </h2>
        <div class="muted" style="font-size: 11.5px; margin-top: 2px;">
          Per-device tuning — never synced to other devices and editable anytime in Settings.
        </div>
      </div>
      <button type="button" class="btn btn-ghost btn-sm" onclick={onSkip} aria-label="Skip resource profile choice">
        <Icon name="x" size={14} />
      </button>
    </div>

    <div class="modal-body" style="gap: 10px;">
      <p class="muted" style="margin: 0; line-height: 1.5;">
        {#if isUpgrade}
          Your existing settings will stay untouched unless you apply a profile below.
        {:else}
          Pick how aggressively Intense Media Downloader should use CPU, RAM, and network concurrency on this device.
        {/if}
        {#if recommendation}
          Detected <strong>{recommendation.logical_cpus} logical CPU(s)</strong>.
        {/if}
      </p>

      <div class="grid-2" style="gap: 10px;">
        {#each recommendation?.presets ?? [] as preset (preset.id)}
          <button
            type="button"
            class="swatch-card"
            class:active={selected === preset.id}
            aria-pressed={selected === preset.id}
            onclick={() => (selected = preset.id)}
          >
            <div class="row" style="justify-content: space-between; width: 100%;">
              <strong style="font-size: 13px;">{preset.label}</strong>
              {#if recommendation?.recommended_profile === preset.id}
                <span class="badge badge-ok">Recommended</span>
              {/if}
            </div>
            <div class="muted" style="font-size: 11.5px; line-height: 1.4;">{preset.description}</div>
            <div class="mono muted" style="font-size: 10.5px; margin-top: 2px;">
              {preset.concurrency} dl · {preset.max_concurrent_conversions} conv · {preset.thumbnail_cache_mb} MB cache · {preset.ui_refresh_interval_ms} ms UI
            </div>
          </button>
        {/each}
      </div>

      <div class="notice notice-info" style="font-size: 12px;">
        Safety checks, file verification, checksums, and provider rate limits are never disabled by any profile.
      </div>
    </div>

    <div class="modal-footer" style="justify-content: space-between;">
      <button type="button" class="btn" onclick={onSkip}>
        {isUpgrade ? 'Keep Current Settings' : 'Skip for Now'}
      </button>
      <button type="button" class="btn btn-primary" onclick={() => onApply(selected)}>
        <Icon name="check" size={14} /> Apply {recommendation?.presets.find((p) => p.id === selected)?.label ?? 'Balanced'}
      </button>
    </div>
  </div>
</div>
