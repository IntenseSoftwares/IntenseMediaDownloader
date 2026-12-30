<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import type { TutorialStep } from '../lib/tutorials';

  interface Props {
    label: string;
    steps: TutorialStep[];
    stepIndex: number;
    onNext: () => void;
    onBack: () => void;
    onSkip: () => void;
    onExit: () => void;
  }

  let { label, steps, stepIndex, onNext, onBack, onSkip, onExit }: Props = $props();

  let currentStep = $derived(steps[stepIndex] ?? null);
  let targetRect = $state<{ top: number; left: number; width: number; height: number } | null>(null);
  let cardStyle = $state('top: 50%; left: 50%; transform: translate(-50%, -50%);');
  let cardEl = $state<HTMLDivElement | null>(null);

  const CARD_W = 356;
  const GAP = 12;
  const MARGIN = 16;

  function computePosition() {
    const step = currentStep;
    if (!step || !step.target) {
      targetRect = null;
      cardStyle = 'top: 50%; left: 50%; transform: translate(-50%, -50%);';
      return;
    }

    const el = document.querySelector(`[data-tour="${step.target}"]`) as HTMLElement | null;
    if (!el) {
      targetRect = null;
      cardStyle = 'top: 50%; left: 50%; transform: translate(-50%, -50%);';
      return;
    }

    const rect = el.getBoundingClientRect();
    if (rect.width === 0 && rect.height === 0) {
      targetRect = null;
      cardStyle = 'top: 50%; left: 50%; transform: translate(-50%, -50%);';
      return;
    }

    const pad = 4;
    targetRect = {
      top: Math.max(0, rect.top - pad),
      left: Math.max(0, rect.left - pad),
      width: rect.width + pad * 2,
      height: rect.height + pad * 2,
    };

    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const cardW = Math.min(CARD_W, vw - MARGIN * 2);
    const cardH = cardEl?.offsetHeight ?? 210;

    let top = 0;
    let left = 0;

    // Prefer right side if target sits in the sidebar
    if (rect.right + GAP + cardW <= vw - MARGIN && rect.left < 280) {
      left = rect.right + GAP;
      top = Math.min(Math.max(MARGIN, rect.top - 6), Math.max(MARGIN, vh - cardH - MARGIN));
    } else if (rect.bottom + GAP + cardH <= vh - MARGIN) {
      // Below target
      top = rect.bottom + GAP;
      left = Math.min(Math.max(MARGIN, rect.left), Math.max(MARGIN, vw - cardW - MARGIN));
    } else if (rect.top - GAP - cardH >= MARGIN) {
      // Above target
      top = rect.top - GAP - cardH;
      left = Math.min(Math.max(MARGIN, rect.left), Math.max(MARGIN, vw - cardW - MARGIN));
    } else if (rect.left - GAP - cardW >= MARGIN) {
      // Left of target
      left = rect.left - GAP - cardW;
      top = Math.min(Math.max(MARGIN, rect.top), Math.max(MARGIN, vh - cardH - MARGIN));
    } else {
      // Centered safe fallback
      cardStyle = `top: 50%; left: 50%; width: ${cardW}px; transform: translate(-50%, -50%);`;
      return;
    }

    cardStyle = `top: ${Math.round(top)}px; left: ${Math.round(left)}px; width: ${cardW}px;`;
  }

  async function syncAndScroll() {
    await tick();
    const step = currentStep;
    if (step?.target) {
      const el = document.querySelector(`[data-tour="${step.target}"]`) as HTMLElement | null;
      if (el) {
        try {
          el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
        } catch {
          // Ignore scroll errors on detached nodes
        }
      }
    }
    await tick();
    computePosition();
    setTimeout(computePosition, 140);
  }

  $effect(() => {
    void stepIndex;
    void currentStep;
    void syncAndScroll();
  });

  function onKeyDown(ev: KeyboardEvent) {
    if (ev.key === 'Escape') {
      ev.preventDefault();
      onExit();
    } else if (ev.key === 'ArrowRight') {
      ev.preventDefault();
      onNext();
    } else if (ev.key === 'ArrowLeft' && stepIndex > 0) {
      ev.preventDefault();
      onBack();
    }
  }

  onMount(() => {
    const onReflow = () => computePosition();
    window.addEventListener('resize', onReflow);
    window.addEventListener('scroll', onReflow, true);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('resize', onReflow);
      window.removeEventListener('scroll', onReflow, true);
      window.removeEventListener('keydown', onKeyDown);
    };
  });
</script>

{#if currentStep}
  <div class="tour-layer" aria-hidden="false">
    <!-- Clickable soft backdrop that exits on intentional click only? Keep safe: backdrop dims without accidental clicks -->
    {#if targetRect}
      <div
        class="tour-spotlight"
        style="top: {targetRect.top}px; left: {targetRect.left}px; width: {targetRect.width}px; height: {targetRect.height}px;"
        aria-hidden="true"
      ></div>
    {:else}
      <div class="tour-dim" aria-hidden="true"></div>
    {/if}

    <div
      bind:this={cardEl}
      class="tour-card"
      style={cardStyle}
      role="dialog"
      aria-modal="false"
      aria-label="{label}: {currentStep.title}"
    >
      <div class="tour-card-head">
        <span class="badge badge-accent">{label}</span>
        <span class="muted" style="font-size: 11px;">Step {stepIndex + 1} of {steps.length}</span>
        <button class="btn btn-ghost btn-sm" style="margin-left: auto; padding: 2px 4px;" onclick={onExit} title="Exit Tutorial (Esc)" aria-label="Exit Tutorial">
          <Icon name="x" size={13} />
        </button>
      </div>
      <h3 class="tour-title">{currentStep.title}</h3>
      <p class="tour-desc">{currentStep.description}</p>
      <div class="tour-progress">
        {#each steps as s, idx (s.id)}
          <span class="tour-dot" class:active={idx === stepIndex} class:done={idx < stepIndex}></span>
        {/each}
      </div>
      <div class="tour-actions">
        <button class="btn btn-ghost btn-sm" onclick={onSkip}>Skip</button>
        <div class="row" style="gap: 6px;">
          <button class="btn btn-sm" onclick={onBack} disabled={stepIndex === 0}>Back</button>
          <button class="btn btn-primary btn-sm" onclick={onNext}>
            {stepIndex + 1 === steps.length ? 'Finish' : 'Next'}
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}
