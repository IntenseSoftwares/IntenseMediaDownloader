<script lang="ts" generics="T">
  import type { Snippet } from 'svelte';

  interface Props {
    items: T[];
    itemHeight?: number;
    height?: string;
    overscan?: number;
    getKey: (item: T, index: number) => string;
    row: Snippet<[T, number]>;
    ariaLabel?: string;
  }

  let {
    items,
    itemHeight = 52,
    height = 'min(62vh, 560px)',
    overscan = 6,
    getKey,
    row,
    ariaLabel = 'Virtualized list',
  }: Props = $props();

  let viewportEl = $state<HTMLDivElement | null>(null);
  let scrollTop = $state(0);
  let viewportHeight = $state(520);

  $effect(() => {
    if (!viewportEl) return;
    const ro = new ResizeObserver((entries) => {
      for (const e of entries) {
        if (e.contentRect.height > 0) {
          viewportHeight = e.contentRect.height;
        }
      }
    });
    ro.observe(viewportEl);
    viewportHeight = viewportEl.clientHeight || 520;
    return () => ro.disconnect();
  });

  let totalHeight = $derived(items.length * itemHeight);
  let startIndex = $derived(Math.max(0, Math.floor(scrollTop / itemHeight) - overscan));
  let visibleCount = $derived(Math.ceil(viewportHeight / itemHeight) + overscan * 2);
  let endIndex = $derived(Math.min(items.length, startIndex + visibleCount));
  let offsetY = $derived(startIndex * itemHeight);
  let visibleSlice = $derived(items.slice(startIndex, endIndex));

  function handleScroll(e: Event) {
    scrollTop = (e.currentTarget as HTMLDivElement).scrollTop;
  }
</script>

<div
  class="virtual-list-viewport"
  style="max-height: {height}; overflow-y: auto; position: relative;"
  bind:this={viewportEl}
  onscroll={handleScroll}
  role="list"
  aria-label={ariaLabel}
>
  <div style="height: {totalHeight}px; position: relative; width: 100%;">
    <div style="transform: translateY({offsetY}px); position: absolute; left: 0; right: 0; top: 0;">
      {#each visibleSlice as item, localIdx (getKey(item, startIndex + localIdx))}
        <div role="listitem" style="min-height: {itemHeight}px;">
          {@render row(item, startIndex + localIdx)}
        </div>
      {/each}
    </div>
  </div>
</div>
