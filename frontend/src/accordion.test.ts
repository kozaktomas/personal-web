import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { clearBody, setBody } from './test-support/dom';
import { init } from './accordion';

// Two skill rows as rendered by templates/partials/skill_bar.html, plus a link without a panel.
function row(id: string, name: string): string {
  return `
<div class="row">
  <div class="col-sm-4"><div class="panel-heading"><h4 class="panel-title">
    <a data-toggle="collapse" href="#${id}" class="collapsed">${name}</a>
  </h4></div></div>
  <div class="col-sm-8">
    <p>${name} description</p>
    <div id="${id}" class="panel-collapse collapse"><div class="panel-body"><p>gif</p></div></div>
  </div>
</div>`;
}

const MARKUP = `${row('golang', 'GoLang')}${row('php', 'PHP')}
<a id="orphan" data-toggle="collapse" href="#missing" class="collapsed">Orphan</a>
<a id="plain" href="#golang">Not a collapse link</a>`;

function link(id: string): HTMLAnchorElement {
  const element = document.querySelector<HTMLAnchorElement>(`a[href="#${id}"][data-toggle]`);
  if (element === null) throw new Error(`no link for #${id}`);
  return element;
}

function panel(id: string): HTMLElement {
  const element = document.getElementById(id);
  if (element === null) throw new Error(`no #${id}`);
  return element;
}

function isOpen(id: string): boolean {
  return panel(id).classList.contains('in');
}

/** Clicks like a user would and returns whether the default action was prevented. */
function click(element: Element): boolean {
  const event = new MouseEvent('click', { bubbles: true, cancelable: true });
  element.dispatchEvent(event);
  return event.defaultPrevented;
}

describe('accordion', () => {
  let cleanup: () => void = () => undefined;

  beforeEach(() => {
    setBody(MARKUP);
  });

  afterEach(() => {
    cleanup();
    clearBody();
  });

  it('sets aria-expanded up front', () => {
    cleanup = init(document);
    expect(link('golang').getAttribute('aria-expanded')).toBe('false');
    expect(link('php').getAttribute('aria-expanded')).toBe('false');
  });

  it('opens and closes a panel and prevents the jump to the anchor', () => {
    cleanup = init(document);

    expect(click(link('golang'))).toBe(true);
    expect(isOpen('golang')).toBe(true);
    expect(link('golang').classList.contains('collapsed')).toBe(false);
    expect(link('golang').getAttribute('aria-expanded')).toBe('true');

    expect(click(link('golang'))).toBe(true);
    expect(isOpen('golang')).toBe(false);
    expect(link('golang').classList.contains('collapsed')).toBe(true);
    expect(link('golang').getAttribute('aria-expanded')).toBe('false');
  });

  it('opens two panels independently', () => {
    cleanup = init(document);

    click(link('golang'));
    click(link('php'));
    expect(isOpen('golang')).toBe(true);
    expect(isOpen('php')).toBe(true);

    click(link('golang'));
    expect(isOpen('golang')).toBe(false);
    expect(isOpen('php')).toBe(true);
    expect(link('php').getAttribute('aria-expanded')).toBe('true');
  });

  it('does nothing for a link whose target does not exist', () => {
    cleanup = init(document);
    const orphan = link('missing');
    let prevented = false;
    expect(() => {
      prevented = click(orphan);
    }).not.toThrow();
    expect(prevented).toBe(true);
    expect(orphan.classList.contains('collapsed')).toBe(true);
    expect(orphan.hasAttribute('aria-expanded')).toBe(false);
    expect(isOpen('golang')).toBe(false);
    expect(isOpen('php')).toBe(false);
  });

  it('does not throw for a href that is not a valid selector', () => {
    setBody('<a data-toggle="collapse" href="#1 [x">Odd</a><a data-toggle="collapse" href="#">Empty</a>');
    cleanup = init(document);
    for (const element of document.querySelectorAll('a')) {
      expect(() => click(element)).not.toThrow();
    }
  });

  it('ignores links without data-toggle', () => {
    cleanup = init(document);
    const plain = document.getElementById('plain');
    if (plain === null) throw new Error('no #plain');
    expect(click(plain)).toBe(false);
    expect(isOpen('golang')).toBe(false);
  });

  it('removes its listeners on cleanup', () => {
    init(document)();
    expect(click(link('golang'))).toBe(false);
    expect(isOpen('golang')).toBe(false);
    expect(link('golang').classList.contains('collapsed')).toBe(true);
  });
});
