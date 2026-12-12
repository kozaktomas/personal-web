/**
 * Shared bits of the two collapse widgets (menu toggle and skill accordion), replacing Bootstrap 3's collapse
 * plugin. The Bootstrap CSS stays: `.collapse` hides an element, `.collapse.in` shows it, and the trigger carries
 * `collapsed` while its target is closed.
 */

/** Class that shows an open `.collapse` element. */
export const OPEN_CLASS = 'in';

/** Class the trigger carries while its target is closed. */
export const COLLAPSED_CLASS = 'collapsed';

/** Releases everything an `init` function attached (event listeners). */
export type Cleanup = () => void;

/**
 * Resolves a `#id` reference (a `data-target` or `href` value) to the element in the trigger's document.
 *
 * Uses `getElementById` rather than `querySelector`, so a value that is not a valid selector cannot throw.
 * Returns `null` for anything that is not `#` followed by at least one character, or when no such element exists.
 */
export function resolveTarget(trigger: Element, reference: string | null): HTMLElement | null {
  if (reference === null || !reference.startsWith('#') || reference.length < 2) {
    return null;
  }
  return trigger.ownerDocument.getElementById(reference.slice(1));
}

/** Writes the trigger's state (`collapsed` class, `aria-expanded`) for an open or closed target. */
export function syncTrigger(trigger: Element, open: boolean): void {
  trigger.classList.toggle(COLLAPSED_CLASS, !open);
  trigger.setAttribute('aria-expanded', String(open));
}

/** Opens a closed target or closes an open one and updates the trigger. Returns whether it is open now. */
export function toggle(trigger: Element, target: Element): boolean {
  const open = target.classList.toggle(OPEN_CLASS);
  syncTrigger(trigger, open);
  return open;
}
