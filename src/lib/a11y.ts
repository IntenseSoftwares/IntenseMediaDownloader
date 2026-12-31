export interface DialogFocusTrapOptions {
  onClose?: () => void;
  initialFocusSelector?: string;
}

const FOCUSABLE_SELECTOR = [
  'a[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  '[tabindex]:not([tabindex="-1"])',
].join(', ');

function getFocusableElements(container: HTMLElement): HTMLElement[] {
  return Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter((el) => {
    if (el.hasAttribute('disabled')) return false;
    if (el.getAttribute('aria-hidden') === 'true') return false;
    const style = window.getComputedStyle(el);
    return style.display !== 'none' && style.visibility !== 'hidden';
  });
}

/**
 * Svelte action providing WCAG-compliant modal dialog focus management:
 * - Saves the triggering element and restores focus on close
 * - Moves focus into the dialog on open
 * - Traps Tab / Shift+Tab within the dialog
 * - Closes on Escape when `onClose` is provided
 */
export function dialogFocusTrap(node: HTMLElement, options: DialogFocusTrapOptions = {}) {
  let opts = options;
  const previouslyFocused = document.activeElement as HTMLElement | null;

  const focusInitial = () => {
    if (opts.initialFocusSelector) {
      const preferred = node.querySelector<HTMLElement>(opts.initialFocusSelector);
      if (preferred) {
        preferred.focus();
        return;
      }
    }
    const items = getFocusableElements(node);
    if (items.length > 0) {
      items[0].focus();
    } else {
      node.setAttribute('tabindex', '-1');
      node.focus();
    }
  };

  const raf = requestAnimationFrame(focusInitial);

  const handleKeyDown = (event: KeyboardEvent) => {
    if (event.key === 'Escape' && opts.onClose) {
      event.preventDefault();
      event.stopPropagation();
      opts.onClose();
      return;
    }
    if (event.key !== 'Tab') return;

    const focusable = getFocusableElements(node);
    if (focusable.length === 0) {
      event.preventDefault();
      return;
    }
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    const active = document.activeElement as HTMLElement | null;

    if (event.shiftKey) {
      if (!active || active === first || !node.contains(active)) {
        event.preventDefault();
        last.focus();
      }
    } else if (!active || active === last || !node.contains(active)) {
      event.preventDefault();
      first.focus();
    }
  };

  node.addEventListener('keydown', handleKeyDown, true);

  return {
    update(next: DialogFocusTrapOptions) {
      opts = next ?? {};
    },
    destroy() {
      cancelAnimationFrame(raf);
      node.removeEventListener('keydown', handleKeyDown, true);
      if (previouslyFocused && typeof previouslyFocused.focus === 'function' && previouslyFocused.isConnected) {
        previouslyFocused.focus();
      }
    },
  };
}

let autoDescCounter = 1;

/**
 * Svelte action that wires accessible names (`aria-label`) and descriptions
 * (`aria-describedby`) onto form controls inside `.setting-row` containers when
 * they do not already declare an explicit label. Re-runs as sections switch.
 */
export function autoLabelSettingRows(root: HTMLElement) {
  const apply = () => {
    const rows = root.querySelectorAll<HTMLElement>('.setting-row');
    rows.forEach((row) => {
      const nameEl = row.querySelector<HTMLElement>('.setting-meta .name');
      const descEl = row.querySelector<HTMLElement>('.setting-meta .desc');
      const nameText = nameEl?.textContent?.trim();
      if (!nameText) return;

      let descId: string | null = null;
      if (descEl && descEl.textContent?.trim()) {
        if (!descEl.id) {
          descEl.id = `imd-setting-desc-${autoDescCounter++}`;
        }
        descId = descEl.id;
      }

      const controls = row.querySelectorAll<HTMLElement>('input, select, textarea');
      controls.forEach((ctrl) => {
        const hasLabel =
          ctrl.hasAttribute('aria-label') ||
          ctrl.hasAttribute('aria-labelledby') ||
          (ctrl.id && root.querySelector(`label[for="${CSS.escape(ctrl.id)}"]`)) ||
          ctrl.closest('label');
        if (!hasLabel) {
          ctrl.setAttribute('aria-label', nameText);
        }
        if (descId && !ctrl.hasAttribute('aria-describedby')) {
          ctrl.setAttribute('aria-describedby', descId);
        }
      });
    });

    // Ensure any icon-only buttons with a `title` also expose an accessible `aria-label`.
    root.querySelectorAll<HTMLButtonElement>('button[title]:not([aria-label])').forEach((btn) => {
      const text = btn.textContent?.trim();
      if (!text) {
        const title = btn.getAttribute('title')?.trim();
        if (title) btn.setAttribute('aria-label', title);
      }
    });
  };

  apply();
  const observer = new MutationObserver(() => apply());
  observer.observe(root, { childList: true, subtree: true });

  return {
    destroy() {
      observer.disconnect();
    },
  };
}

