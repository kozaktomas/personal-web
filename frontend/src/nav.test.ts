import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { clearBody, setBody } from './test-support/dom';
import { init } from './nav';

// Markup as rendered by templates/partials/nav.html.
const MARKUP = `
<nav class="no-print">
  <button type="button" class="navbar-toggle collapsed" data-toggle="collapse"
          data-target="#nav-tabis" aria-expanded="false"><span class="tittle">MENU</span></button>
  <div class="collapse navbar-collapse" id="nav-tabis"><ul><li><a href="/">About me</a></li></ul></div>
</nav>`;

function button(): HTMLButtonElement {
  const element = document.querySelector<HTMLButtonElement>('.navbar-toggle');
  if (element === null) throw new Error('no menu button');
  return element;
}

function menu(): HTMLElement {
  const element = document.getElementById('nav-tabis');
  if (element === null) throw new Error('no #nav-tabis');
  return element;
}

describe('nav', () => {
  let cleanup: () => void = () => undefined;

  beforeEach(() => {
    setBody(MARKUP);
  });

  afterEach(() => {
    cleanup();
    clearBody();
  });

  it('opens and closes the menu', () => {
    cleanup = init(document);

    button().click();
    expect(menu().classList.contains('in')).toBe(true);
    expect(button().classList.contains('collapsed')).toBe(false);
    expect(button().getAttribute('aria-expanded')).toBe('true');

    button().click();
    expect(menu().classList.contains('in')).toBe(false);
    expect(button().classList.contains('collapsed')).toBe(true);
    expect(button().getAttribute('aria-expanded')).toBe('false');
  });

  it('keeps the other classes', () => {
    cleanup = init(document);
    button().click();
    expect([...menu().classList]).toEqual(['collapse', 'navbar-collapse', 'in']);
    expect([...button().classList]).toEqual(['navbar-toggle']);
  });

  it('ignores a button whose target does not exist', () => {
    menu().remove();
    cleanup = init(document);
    expect(() => {
      button().click();
    }).not.toThrow();
    expect(button().classList.contains('collapsed')).toBe(true);
    expect(button().getAttribute('aria-expanded')).toBe('false');
  });

  it('only wires buttons inside root', () => {
    const container = document.createElement('div');
    document.body.append(container);
    cleanup = init(container);
    button().click();
    expect(menu().classList.contains('in')).toBe(false);
  });

  it('removes its listeners on cleanup', () => {
    init(document)();
    button().click();
    expect(menu().classList.contains('in')).toBe(false);
    expect(button().getAttribute('aria-expanded')).toBe('false');
  });
});
