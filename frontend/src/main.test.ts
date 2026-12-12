import { afterEach, describe, expect, it, vi } from 'vitest';

describe('main', () => {
  afterEach(() => {
    document.body.innerHTML = '';
    vi.resetModules();
  });

  it('wires the menu and the accordion when the bundle loads', async () => {
    document.body.innerHTML = `
      <button type="button" class="navbar-toggle collapsed" data-target="#nav-tabis">MENU</button>
      <div class="collapse navbar-collapse" id="nav-tabis"></div>
      <a data-toggle="collapse" href="#golang" class="collapsed">GoLang</a>
      <div id="golang" class="panel-collapse collapse"></div>`;

    await import('./main');

    document.querySelector<HTMLButtonElement>('.navbar-toggle')?.click();
    document.querySelector<HTMLAnchorElement>('a[href="#golang"]')?.click();
    expect(document.getElementById('nav-tabis')?.classList.contains('in')).toBe(true);
    expect(document.getElementById('golang')?.classList.contains('in')).toBe(true);
  });
});
