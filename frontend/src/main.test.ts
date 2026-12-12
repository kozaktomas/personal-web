import { afterEach, describe, expect, it, vi } from 'vitest';
import { clearBody, setBody } from './test-support/dom';

describe('main', () => {
  afterEach(() => {
    clearBody();
    vi.unstubAllGlobals();
    vi.resetModules();
  });

  it('wires the menu and the accordion when the bundle loads', async () => {
    setBody(`
      <button type="button" class="navbar-toggle collapsed" data-target="#nav-tabis">MENU</button>
      <div class="collapse navbar-collapse" id="nav-tabis"></div>
      <a data-toggle="collapse" href="#golang" class="collapsed">GoLang</a>
      <div id="golang" class="panel-collapse collapse"></div>`);

    await import('./main');

    document.querySelector<HTMLButtonElement>('.navbar-toggle')?.click();
    document.querySelector<HTMLAnchorElement>('a[href="#golang"]')?.click();
    expect(document.getElementById('nav-tabis')?.classList.contains('in')).toBe(true);
    expect(document.getElementById('golang')?.classList.contains('in')).toBe(true);
  });

  it('wires the contact form when the page has one', async () => {
    setBody(`
      <div id="contact_success" hidden></div>
      <form id="contact_form_main">
        <div id="contact_form_messages"></div>
        <input name="name"><input name="email"><textarea name="content"></textarea>
        <p class="integral"></p><input name="captcha"><input type="submit">
        <input name="website"><input type="hidden" name="captcha_token" value="t">
      </form>`);
    const fetchMock = vi.fn<typeof fetch>();
    vi.stubGlobal('fetch', fetchMock);

    await import('./main');

    const form = document.getElementById('contact_form_main');
    const event = new Event('submit', { cancelable: true });
    form?.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    expect(fetchMock).not.toHaveBeenCalled();
    expect(document.querySelectorAll('#contact_form_messages .alert-danger')).toHaveLength(2);
  });
});
