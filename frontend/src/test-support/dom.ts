/**
 * Test helpers for building fixtures without HTML string sinks: `frontend/src` must not use them (design §10),
 * tests included, so fixtures are parsed with `DOMParser` and moved into the document.
 */

/** Replaces the children of `document.body` with the parsed `html`. */
export function setBody(html: string): void {
  const parsed = new DOMParser().parseFromString(html, 'text/html');
  document.body.replaceChildren(...[...parsed.body.childNodes].map((node) => document.importNode(node, true)));
}

/** Removes everything from `document.body`. */
export function clearBody(): void {
  document.body.replaceChildren();
}
