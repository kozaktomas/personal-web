/**
 * Resumé skill accordion (design §10): clicking a skill name shows or hides its GIF panel. Like Bootstrap 3's
 * collapse without `data-parent`, every panel opens and closes independently, so several can be open at once.
 */
import { type Cleanup, OPEN_CLASS, resolveTarget, syncTrigger, toggle } from './collapse';

/** The skill links; `href` is `#<panel id>`. */
export const LINK_SELECTOR = 'a[data-toggle="collapse"][href^="#"]';

/**
 * Wires every skill link under `root`. A click is always `preventDefault`ed (no jump to the anchor) and toggles
 * `in` on the panel, `collapsed` on the link and the link's `aria-expanded`; a link whose panel does not exist does
 * nothing. `aria-expanded` is also set up front from the panel's current state. Returns a function that removes the
 * listeners again.
 */
export function init(root: ParentNode): Cleanup {
  const cleanups: Cleanup[] = [];
  for (const link of root.querySelectorAll<HTMLAnchorElement>(LINK_SELECTOR)) {
    const initial = resolveTarget(link, link.getAttribute('href'));
    if (initial !== null) {
      syncTrigger(link, initial.classList.contains(OPEN_CLASS));
    }
    const onClick = (event: MouseEvent): void => {
      event.preventDefault();
      // Resolved on every click: the panel may be added or replaced after init.
      const target = resolveTarget(link, link.getAttribute('href'));
      if (target !== null) {
        toggle(link, target);
      }
    };
    link.addEventListener('click', onClick);
    cleanups.push(() => {
      link.removeEventListener('click', onClick);
    });
  }
  return () => {
    for (const cleanup of cleanups) {
      cleanup();
    }
  };
}
