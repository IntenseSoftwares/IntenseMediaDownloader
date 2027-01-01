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
    onChange: (next: string) => void;
  }

  let {
    value,
    options,
    ariaLabel = 'Select option',
    placeholder = 'Select…',
    disabled = false,
    width = '100%',
    onChange,
  }: Props = $props();

  let open = $state(false);
  let activeIdx = $state(0);
  let openUp = $state(false);
  let triggerEl = $state<HTMLButtonElement | null>(null);
  let listId = `imd-listbox-${Math.random().toString(36).slice(2, 9)}`;

  let selectedOption = $derived(options.find((o) => o.value === value) ?? null);

  function toggle() {
    if (disabled) return;
    if (!open && triggerEl) {
      const rect = triggerEl.getBoundingClientRect();
      openUp = window.innerHeight - rect.bottom < 220 && rect.top > 220;
      const curIdx = options.findIndex((o) => o.value === value);
      activeIdx = curIdx >= 0 ? curIdx : 0;
    }
    open = !open;
  }

  function choose(opt: SelectOption) {
    if (opt.disabled) return;
    onChange(opt.value);
    open = false;
    triggerEl?.focus();
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (disabled) return;
    if (!open) {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp' || e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        toggle();
      }
      return;
    }
    if (e.key === 'Escape') {
      e.preventDefault();
      open = false;
      triggerEl?.focus();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      activeIdx = Math.min(options.length - 1, activeIdx + 1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      activeIdx = Math.max(0, activeIdx - 1);
    } else if (e.key === 'Home') {
      e.preventDefault();
      activeIdx = 0;
    } else if (e.key === 'End') {
      e.preventDefault();
      activeIdx = Math.max(0, options.length - 1);
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      const opt = options[activeIdx];
      if (opt) choose(opt);
    }
  }

  function handleOutside(e: MouseEvent) {
    if (!open) return;
    if (triggerEl && !triggerEl.closest('.custom-select')?.contains(e.target as Node)) {
      open = false;
    }
  }
</script>

<svelte:window onclick={handleOutside} />

<div class="custom-select" style="width: {width};">
  <button
    type="button"
    bind:this={triggerEl}
    class="select custom-select-trigger"
    role="combobox"
    aria-label={ariaLabel}
    aria-expanded={open}
    aria-controls={listId}
    aria-haspopup="listbox"
    {disabled}
    onclick={toggle}
    onkeydown={handleKeyDown}
  >
    <span class="cell-truncate">{selectedOption?.label ?? placeholder}</span>
    <span class="custom-select-caret" aria-hidden="true">
      <Icon name="chevron-down" size={13} />
    </span>
  </button>

  {#if open}
    <ul
      id={listId}
      role="listbox"
      aria-label={ariaLabel}
      class="custom-select-menu {openUp ? 'open-up' : ''}"
    >
      {#each options as opt, idx (opt.value)}
        <li role="presentation">
          <button
            type="button"
            role="option"
            aria-selected={opt.value === value}
            disabled={opt.disabled}
            class="custom-select-option {opt.value === value ? 'selected' : ''} {idx === activeIdx ? 'focused' : ''}"
            onclick={() => choose(opt)}
            onmouseenter={() => (activeIdx = idx)}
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
