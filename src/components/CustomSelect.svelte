<script lang="ts" module>
  let nextSelectSeq = 1;
</script>

<script lang="ts">
  import Icon from './Icon.svelte';

  export interface SelectOption {
    value: string;
    label: string;
    disabled?: boolean;
  }

  interface Props {
    value: string;
    options: SelectOption[];
    ariaLabel?: string;
    placeholder?: string;
    disabled?: boolean;
    width?: string;
    flex?: string;
    compact?: boolean;
    searchable?: boolean;
    onChange: (next: string) => void;
  }

  let {
    value,
    options,
    ariaLabel = 'Select option',
    placeholder = 'Select…',
    disabled = false,
    width,
    flex,
    compact = false,
    searchable = false,
    onChange,
  }: Props = $props();

  let open = $state(false);
  let activeIdx = $state(0);
  let openUp = $state(false);
  let menuStyle = $state('');
  let typeBuffer = '';
  let typeTimer: ReturnType<typeof setTimeout> | null = null;
  let triggerEl = $state<HTMLButtonElement | null>(null);
  let menuEl = $state<HTMLUListElement | null>(null);
  const listId = `imd-listbox-${nextSelectSeq++}`;

  let selectedOption = $derived(options.find((o) => o.value === value) ?? null);
  let styleAttr = $derived(
    [width ? `width: ${width};` : '', flex ? `flex: ${flex};` : ''].filter(Boolean).join(' ') || undefined,
  );

  function firstEnabledIndex(start: number, dir: 1 | -1): number {
    if (options.length === 0) return 0;
    let idx = start;
    for (let i = 0; i < options.length; i += 1) {
      if (idx < 0) idx = options.length - 1;
      if (idx >= options.length) idx = 0;
      if (!options[idx].disabled) return idx;
      idx += dir;
    }
    return 0;
  }

  function updatePosition() {
    if (!triggerEl) return;
    const rect = triggerEl.getBoundingClientRect();
    const spaceBelow = window.innerHeight - rect.bottom - 10;
    const spaceAbove = rect.top - 10;
    const desired = Math.min(264, Math.max(88, options.length * 34 + 12));
    openUp = spaceBelow < desired && spaceAbove > spaceBelow;
    const maxH = Math.max(120, Math.min(264, openUp ? spaceAbove : spaceBelow));
    const minW = Math.max(rect.width, 132);
    const maxLeft = Math.max(8, window.innerWidth - minW - 8);
    const left = Math.min(Math.max(8, rect.left), maxLeft);
    menuStyle = openUp
      ? `position: fixed; left: ${left}px; bottom: ${window.innerHeight - rect.top + 5}px; width: ${minW}px; max-height: ${maxH}px; right: auto; top: auto;`
      : `position: fixed; left: ${left}px; top: ${rect.bottom + 5}px; width: ${minW}px; max-height: ${maxH}px; right: auto; bottom: auto;`;
  }

  function openMenu() {
    if (disabled || options.length === 0) return;
    updatePosition();
    const curIdx = options.findIndex((o) => o.value === value && !o.disabled);
    activeIdx = curIdx >= 0 ? curIdx : firstEnabledIndex(0, 1);
    open = true;
    queueMicrotask(() => scrollActiveIntoView());
  }

  function toggle() {
    if (disabled) return;
    if (open) {
      open = false;
    } else {
      openMenu();
    }
  }

  function choose(opt: SelectOption) {
    if (opt.disabled) return;
    onChange(opt.value);
    open = false;
    triggerEl?.focus();
  }

  function scrollActiveIntoView() {
    const el = menuEl?.querySelector(`[data-opt-idx="${activeIdx}"]`) as HTMLElement | null;
    el?.scrollIntoView({ block: 'nearest' });
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (disabled) return;
    if (!open) {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp' || e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        openMenu();
        return;
      }
      if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
        handleTypeAhead(e.key, false);
      }
      return;
    }
    if (e.key === 'Escape' || e.key === 'Tab') {
      if (e.key === 'Escape') e.preventDefault();
      open = false;
      if (e.key === 'Escape') triggerEl?.focus();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      activeIdx = firstEnabledIndex(activeIdx + 1, 1);
      scrollActiveIntoView();
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      activeIdx = firstEnabledIndex(activeIdx - 1, -1);
      scrollActiveIntoView();
    } else if (e.key === 'Home') {
      e.preventDefault();
      activeIdx = firstEnabledIndex(0, 1);
      scrollActiveIntoView();
    } else if (e.key === 'End') {
      e.preventDefault();
      activeIdx = firstEnabledIndex(options.length - 1, -1);
      scrollActiveIntoView();
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      const opt = options[activeIdx];
      if (opt && !opt.disabled) choose(opt);
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey && (searchable || options.length >= 4)) {
      handleTypeAhead(e.key, true);
    }
  }

  function handleTypeAhead(ch: string, isOpen: boolean) {
    typeBuffer += ch.toLowerCase();
    if (typeTimer) clearTimeout(typeTimer);
    typeTimer = setTimeout(() => {
      typeBuffer = '';
    }, 650);
    const hit = options.findIndex(
      (o) => !o.disabled && o.label.toLowerCase().startsWith(typeBuffer),
    );
    if (hit >= 0) {
      if (isOpen) {
        activeIdx = hit;
        scrollActiveIntoView();
      } else {
        onChange(options[hit].value);
      }
    }
  }

  function handleOutside(e: MouseEvent) {
    if (!open) return;
    const t = e.target as Node;
    if (!triggerEl?.contains(t) && !menuEl?.contains(t)) {
      open = false;
    }
  }

  function handleViewportChange() {
    if (open) updatePosition();
  }

  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }
</script>

<svelte:window onclick={handleOutside} onresize={handleViewportChange} onscroll={handleViewportChange} />

<div class="custom-select" class:compact style={styleAttr}>
  <button
    type="button"
    bind:this={triggerEl}
    class="select custom-select-trigger"
    class:compact
    class:open
    role="combobox"
    aria-label={ariaLabel}
    aria-expanded={open}
    aria-controls={listId}
    aria-haspopup="listbox"
    aria-activedescendant={open ? `${listId}-opt-${activeIdx}` : undefined}
    {disabled}
    onclick={toggle}
    onkeydown={handleKeyDown}
  >
    <span class="cell-truncate">{selectedOption?.label ?? placeholder}</span>
    <span class="custom-select-caret" class:rotated={open} aria-hidden="true">
      <Icon name="chevron-down" size={compact ? 11 : 13} />
    </span>
  </button>

  {#if open}
    <ul
      bind:this={menuEl}
      use:portal
      id={listId}
      role="listbox"
      aria-label={ariaLabel}
      class="custom-select-menu {openUp ? 'open-up' : ''}"
      style={menuStyle}
    >
      {#each options as opt, idx (opt.value)}
        <li role="presentation">
          <button
            id={`${listId}-opt-${idx}`}
            data-opt-idx={idx}
            type="button"
            role="option"
            aria-selected={opt.value === value}
            disabled={opt.disabled}
            class="custom-select-option {opt.value === value ? 'selected' : ''} {idx === activeIdx ? 'focused' : ''}"
            onclick={() => choose(opt)}
            onmouseenter={() => { if (!opt.disabled) activeIdx = idx; }}
          >
            <span class="cell-truncate">{opt.label}</span>
            {#if opt.value === value}
              <Icon name="check" size={13} />
            {/if}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</div>
