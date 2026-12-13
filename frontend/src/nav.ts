/**
 * Mobile menu toggle (design §10): the `MENU` button shows and hides the navigation below 768 px, where Bootstrap's
 * CSS collapses `#nav-tabis`.
 */
import { type Cleanup, resolveTarget, toggle } from './collapse';

/** The menu button. */
export const TOGGLE_SELECTOR = '.navbar-toggle[data-target="#nav-tabis"]';

/**
 * Wires every menu button under `root`: a click toggles `in` on its `data-target`, `collapsed` on the button and
 * the button's `aria-expanded`. Returns a function that removes the listeners again.
 */
export function init(root: ParentNode): Cleanup {
  const cleanups: Cleanup[] = [];
  for (const button of root.querySelectorAll<HTMLElement>(TOGGLE_SELECTOR)) {
    const onClick = (): void => {
      const target = resolveTarget(button, button.getAttribute('data-target'));
      if (target !== null) {
        toggle(button, target);
      }
    };
    button.addEventListener('click', onClick);
    cleanups.push(() => {
      button.removeEventListener('click', onClick);
    });
  }
  return () => {
    for (const cleanup of cleanups) {
      cleanup();
    }
  };
}
