/**
 * Entry point of the frontend bundle (`/assets/js/app.js`, design §10): wires the interactive bits of the
 * server-rendered pages once the DOM is parsed.
 */
import { init as initAccordion } from './accordion';
import { FORM_SELECTOR, init as initContact } from './contact';
import { init as initNav } from './nav';

/** Initialises every widget on the page. */
function start(): void {
  initNav(document);
  initAccordion(document);
  if (document.querySelector(FORM_SELECTOR) !== null) {
    initContact(document);
  }
}

// The bundle is a module script, which runs deferred: normally the document is already parsed ("interactive")
// and DOMContentLoaded is about to fire. Waiting for it only when still loading covers both orders.
if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', start, { once: true });
} else {
  start();
}
