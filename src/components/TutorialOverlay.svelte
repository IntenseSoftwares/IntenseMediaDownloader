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
  let missingNote = $state<string | null>(null);
  let navDirection = $state<'forward' | 'back'>('forward');
  let prevIndex = -1;
  let settleTimer: ReturnType<typeof setTimeout> | null = null;
  let rafId = 0;

  const CARD_W = 372;
  const GAP = 14;
  const MARGIN = 16;
  const HEADER_CLEARANCE = 24;

  function findScrollContainer(el: HTMLElement): HTMLElement | null {
    let cur = el.parentElement;
    while (cur && cur !== document.body) {
      const style = window.getComputedStyle(cur);
      const overflowY = style.overflowY;
      if ((overflowY === 'auto' || overflowY === 'scroll') && cur.scrollHeight > cur.clientHeight + 2) {
        return cur;
      }
      cur = cur.parentElement;
    }
    return null;
  }

  function locateTarget(step: TutorialStep | null): HTMLElement | null {
    if (!step) return null;
    const candidates = [step.target, step.fallbackTarget].filter(
      (t): t is string => typeof t === 'string' && t.length > 0,
    );
    for (const key of candidates) {
      const el = document.querySelector(`[data-tour="${key}"]`) as HTMLElement | null;
      if (!el) continue;
      const rect = el.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) return el;
    }
    return null;
  }

  function isElementComfortablyVisible(el: HTMLElement): boolean {
    const rect = el.getBoundingClientRect();
    const container = findScrollContainer(el);
    if (!container) {
      return rect.top >= MARGIN + HEADER_CLEARANCE && rect.bottom <= window.innerHeight - MARGIN;
    }
    const cRect = container.getBoundingClientRect();
    const safeTop = cRect.top + HEADER_CLEARANCE;
    const safeBottom = cRect.bottom - MARGIN;
    return rect.top >= safeTop && rect.bottom <= safeBottom;
  }

  function scrollTargetIntoView(el: HTMLElement) {
    const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    const behavior: ScrollBehavior = reduced ? 'auto' : 'smooth';
    const container = findScrollContainer(el);

    if (container) {
      if (isElementComfortablyVisible(el)) return;
      const eRect = el.getBoundingClientRect();
      const cRect = container.getBoundingClientRect();
      // Place target consistently near the upper band of its scroll container, clear of fixed headers.
      const offsetWithinContainer = eRect.top - cRect.top;
      const targetScrollTop = Math.max(
        0,
        Math.min(
          container.scrollHeight - container.clientHeight,
          container.scrollTop + offsetWithinContainer - HEADER_CLEARANCE,
        ),
      );
      container.scrollTo({ top: targetScrollTop, behavior });
      return;
    }

    if (!isElementComfortablyVisible(el)) {
      try {
        el.scrollIntoView({ block: 'start', inline: 'nearest', behavior });
      } catch {
        // Ignore detached elements
      }
    }
  }

  function rectsOverlap(
    a: { top: number; left: number; width: number; height: number },
    b: { top: number; left: number; width: number; height: number },
  ): boolean {
    return (
      a.left < b.left + b.width &&
      a.left + a.width > b.left &&
      a.top < b.top + b.height &&
      a.top + a.height > b.top
    );
  }

  function computePosition() {
    const step = currentStep;
    const el = locateTarget(step);
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const cardW = Math.min(CARD_W, vw - MARGIN * 2);

    if (!step || !el) {
      targetRect = null;
      missingNote = step?.missingReason ?? null;
      cardStyle = `top: 50%; left: 50%; width: ${cardW}px; transform: translate(-50%, -50%);`;
      return;
    }

    const usedFallback = step.target && el.getAttribute('data-tour') !== step.target;
    missingNote = usedFallback ? (step.missingReason ?? null) : null;

    const raw = el.getBoundingClientRect();
    const pad = 4;
    const spot = {
      top: Math.max(0, raw.top - pad),
      left: Math.max(0, raw.left - pad),
      width: Math.min(vw, raw.width + pad * 2),
      height: Math.min(vh, raw.height + pad * 2),
    };
    targetRect = spot;

    const cardH = cardEl?.offsetHeight ?? 230;
    const clampLeft = (x: number) => Math.min(Math.max(MARGIN, x), Math.max(MARGIN, vw - cardW - MARGIN));
    const clampTop = (y: number) => Math.min(Math.max(MARGIN, y), Math.max(MARGIN, vh - cardH - MARGIN));

    // Candidate tooltip placements evaluated strictly to avoid covering the highlighted control.
    const candidates: { top: number; left: number; width: number; height: number }[] = [];

    // 1. Sidebar target: prefer right side so vertical nav stays completely unobstructed.
    if (raw.left < 270 && raw.right + GAP + cardW <= vw - MARGIN) {
      candidates.push({
        top: clampTop(raw.top - 4),
        left: raw.right + GAP,
        width: cardW,
        height: cardH,
      });
    }
    // 2. Below target (natural top-to-bottom progression).
    if (spot.top + spot.height + GAP + cardH <= vh - MARGIN) {
      candidates.push({
        top: spot.top + spot.height + GAP,
        left: clampLeft(spot.left),
        width: cardW,
        height: cardH,
      });
    }
    // 3. Above target.
    if (spot.top - GAP - cardH >= MARGIN) {
      candidates.push({
        top: spot.top - GAP - cardH,
        left: clampLeft(spot.left),
        width: cardW,
        height: cardH,
      });
    }
    // 4. Right of target.
    if (spot.left + spot.width + GAP + cardW <= vw - MARGIN) {
      candidates.push({
        top: clampTop(spot.top),
        left: spot.left + spot.width + GAP,
        width: cardW,
        height: cardH,
      });
    }
    // 5. Left of target.
    if (spot.left - GAP - cardW >= MARGIN) {
      candidates.push({
        top: clampTop(spot.top),
        left: spot.left - GAP - cardW,
        width: cardW,
        height: cardH,
      });
    }

    const best = candidates.find((c) => !rectsOverlap(c, spot));
    if (best) {
      cardStyle = `top: ${Math.round(best.top)}px; left: ${Math.round(best.left)}px; width: ${cardW}px;`;
      return;
    }

    // Last-resort anchored corner away from target vertical center (never freezes).
    const dockBottom = raw.top + raw.height / 2 < vh / 2;
    const fallbackTop = dockBottom ? Math.max(MARGIN, vh - cardH - MARGIN) : MARGIN;
    const fallbackLeft = clampLeft(vw - cardW - MARGIN);
    cardStyle = `top: ${Math.round(fallbackTop)}px; left: ${Math.round(fallbackLeft)}px; width: ${cardW}px;`;
  }

  async function syncAndScroll() {
    if (settleTimer) clearTimeout(settleTimer);
    if (rafId) cancelAnimationFrame(rafId);

    // Wait briefly so Svelte finishes mounting newly navigated pages / settings sections.
    await tick();
    await new Promise((r) => setTimeout(r, 40));
    await tick();

    const step = currentStep;
    if (!step) return;

    const el = locateTarget(step);
    if (!el && step.whenMissing === 'skip') {
      // Gracefully skip unavailable optional steps without freezing or showing a broken spotlight.
      if (navDirection === 'back' && stepIndex > 0) {
        onBack();
      } else {
        onNext();
      }
      return;
    }

    if (el) {
      scrollTargetIntoView(el);
    }

    rafId = requestAnimationFrame(() => {
      computePosition();
      settleTimer = setTimeout(computePosition, 260);
    });
  }

  $effect(() => {
    const idx = stepIndex;
    if (prevIndex >= 0 && idx < prevIndex) navDirection = 'back';
    else navDirection = 'forward';
    prevIndex = idx;
    void currentStep;
    void syncAndScroll();
  });

  function onKeyDown(ev: KeyboardEvent) {
    if (ev.key === 'Escape') {
      ev.preventDefault();
      onExit();
    } else if (ev.key === 'ArrowRight') {
      ev.preventDefault();
      navDirection = 'forward';
      onNext();
    } else if (ev.key === 'ArrowLeft' && stepIndex > 0) {
      ev.preventDefault();
      navDirection = 'back';
      onBack();
    }
  }

  onMount(() => {
    const onReflow = () => computePosition();
    window.addEventListener('resize', onReflow);
    window.addEventListener('scroll', onReflow, true);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      if (settleTimer) clearTimeout(settleTimer);
      if (rafId) cancelAnimationFrame(rafId);
      window.removeEventListener('resize', onReflow);
      window.removeEventListener('scroll', onReflow, true);
      window.removeEventListener('keydown', onKeyDown);
    };
  });
</script>

{#if currentStep}
  <div class="tour-layer" aria-hidden="false">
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
      {#if missingNote}
        <p class="muted" style="margin: 8px 0 0; font-size: 11.5px; border-left: 2px solid var(--accent-border); padding-left: 8px;">
          {missingNote}
        </p>
      {/if}
      <div class="tour-progress" aria-hidden="true">
        {#each steps as s, idx (s.id)}
          <span class="tour-dot" class:active={idx === stepIndex} class:done={idx < stepIndex}></span>
        {/each}
      </div>
      <div class="tour-actions">
        <button class="btn btn-ghost btn-sm" onclick={onSkip}>Skip</button>
        <div class="row" style="gap: 6px;">
          <button class="btn btn-sm" onclick={() => { navDirection = 'back'; onBack(); }} disabled={stepIndex === 0}>Back</button>
          <button class="btn btn-primary btn-sm" onclick={() => { navDirection = 'forward'; onNext(); }}>
            {stepIndex + 1 === steps.length ? 'Finish' : 'Next'}
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}
