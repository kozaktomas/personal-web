/// <reference types="vite/client" />
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { clearBody, setBody } from '../test-support/dom';
import { MSG_NETWORK } from './api';
import { init } from './index';
import { MSG_CAPTCHA_REQUIRED, MSG_CONTENT_REQUIRED, MSG_EMAIL_INVALID } from './validate';

// The server's integral partial, so the rebuilt MathML is compared with what the server renders.
const PARTIALS = import.meta.glob<string>('../../../templates/partials/integral.html', {
  query: '?raw',
  import: 'default',
  eager: true,
});

interface Challenge {
  d3: number;
  d0: number;
  lower: number;
  upper: number;
}

function integralMarkup(challenge: Challenge): string {
  const template = Object.values(PARTIALS)[0];
  if (template === undefined) throw new Error('templates/partials/integral.html not found');
  return template
    .replace(/\{#-[\s\S]*?-#\}/, '')
    .trim()
    .replace(/\{\{ challenge\.(d3|d0|lower|upper) \}\}/g, (_, key: keyof Challenge) => String(challenge[key]));
}

const OLD: Challenge = { d3: 31, d0: 3, lower: 2, upper: 4 };
const NEW: Challenge = { d3: 17, d0: 2, lower: 2, upper: 4 };
const SUCCESS = 'Wonderful job! Thank You. Your Message has been submitted and I will respond ASAP!';

// The parts of templates/pages/contact.html the client touches.
function pageMarkup(): string {
  return `
<div class="row">
  <div id="contact_success" hidden></div>
  <form action="/contact" method="post" id="contact_form_main" class="contact-form" novalidate>
    <div id="contact_form_messages" role="alert" aria-live="polite"></div>
    <ul class="row">
      <li><label><input type="text" name="name" id="contact_form_main_name"></label></li>
      <li><label><input type="text" name="email" id="contact_form_main_email"></label></li>
      <li><label><textarea name="content" id="contact_form_main_content"></textarea></label></li>
      <li>${integralMarkup(OLD)}<label><input type="number" name="captcha" id="contact_form_main_captcha"></label></li>
      <li><input type="submit" name="send" value="SEND MESSAGE" class="contact-form-button" id="contact_form_main_button"></li>
    </ul>
    <div class="hp-field" aria-hidden="true"><label>Website<input type="text" name="website" tabindex="-1"></label></div>
    <input type="hidden" name="captcha_token" value="old-token">
  </form>
</div>`;
}

function get<T extends Element>(selector: string, type: new () => T): T {
  const element = document.querySelector(selector);
  if (!(element instanceof type)) throw new Error(`no ${selector}`);
  return element;
}

const form = (): HTMLFormElement => get('#contact_form_main', HTMLFormElement);
const field = (name: string): HTMLInputElement => get(`input[name="${name}"]`, HTMLInputElement);
const content = (): HTMLTextAreaElement => get('textarea[name="content"]', HTMLTextAreaElement);
const button = (): HTMLInputElement => get('#contact_form_main_button', HTMLInputElement);
const messages = (): HTMLElement => get('#contact_form_messages', HTMLElement);
const success = (): HTMLElement => get('#contact_success', HTMLElement);
const integral = (): HTMLElement => get('p.integral', HTMLElement);

function alerts(): string[] {
  return [...messages().children].map((child) => {
    expect(child.tagName).toBe('DIV');
    expect(child.className).toBe('alert alert-danger');
    return child.textContent;
  });
}

function fill(values: { name?: string; email?: string; content?: string; answer?: string }): void {
  field('name').value = values.name ?? '';
  field('email').value = values.email ?? '';
  content().value = values.content ?? '';
  field('captcha').value = values.answer ?? '';
}

function submit(): void {
  form().dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
}

/** The parsed JSON body of a mocked fetch call. */
function bodyOf(request: RequestInit | undefined): unknown {
  if (typeof request?.body !== 'string') throw new Error('request body is not a string');
  const body: unknown = JSON.parse(request.body);
  return body;
}

function jsonResponse(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
}

/**
 * Name, attributes and text of a subtree, for comparing DOM structure without serializing it. Namespaces are left
 * out: happy-dom's HTML parser keeps the children of `<math>` in the XHTML namespace (browsers put them into
 * MathML), so the server markup parsed here cannot serve as the namespace reference; see `mathNamespaces`.
 */
type Tree = [name: string, attributes: string[], children: (Tree | string)[]];

function describeTree(element: Element): Tree {
  return [
    element.localName,
    [...element.attributes].map((attribute) => `${attribute.name}=${attribute.value}`).sort(),
    [...element.childNodes].map((node) => (node instanceof Element ? describeTree(node) : (node.textContent ?? ''))),
  ];
}

/** The distinct namespaces of every element below `p.integral`. */
function mathNamespaces(): (string | null)[] {
  return [...new Set([...integral().querySelectorAll('*')].map((element) => element.namespaceURI))];
}

function parsedIntegral(challenge: Challenge): Element {
  const parsed = new DOMParser().parseFromString(integralMarkup(challenge), 'text/html');
  const paragraph = parsed.querySelector('p.integral');
  if (paragraph === null) throw new Error('partial has no p.integral');
  return paragraph;
}

describe('contact form', () => {
  let cleanup: () => void = () => undefined;
  let fetchMock: ReturnType<typeof vi.fn<typeof fetch>>;

  beforeEach(() => {
    setBody(pageMarkup());
    fetchMock = vi.fn<typeof fetch>();
    vi.stubGlobal('fetch', fetchMock);
    cleanup = init(document);
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    clearBody();
  });

  it('starts from the server-rendered integral', () => {
    expect(describeTree(integral())).toEqual(describeTree(parsedIntegral(OLD)));
  });

  it('shows client-side errors without a request', () => {
    fill({ email: 'foo', content: '' });
    const event = new Event('submit', { cancelable: true });
    form().dispatchEvent(event);

    expect(event.defaultPrevented).toBe(true);
    expect(fetchMock).not.toHaveBeenCalled();
    expect(alerts()).toEqual([MSG_EMAIL_INVALID, MSG_CONTENT_REQUIRED, MSG_CAPTCHA_REQUIRED]);
    expect(messages().hidden).toBe(false);
  });

  it('sends JSON and shows the success message', async () => {
    const scroll = vi.fn();
    success().scrollIntoView = scroll;
    fetchMock.mockResolvedValue(jsonResponse(200, { status: 'ok', message: SUCCESS }));
    messages().replaceChildren(document.createElement('div'));
    fill({ name: 'Jan', email: 'jan@example.com', content: 'Hello there', answer: '42' });
    field('website').value = '';
    submit();

    await vi.waitFor(() => {
      expect(success().hidden).toBe(false);
    });
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, request] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe('/api/v1/contact');
    expect(request?.method).toBe('POST');
    expect(request?.credentials).toBe('same-origin');
    expect(request?.headers).toEqual({ 'Content-Type': 'application/json' });
    expect(bodyOf(request)).toEqual({
      name: 'Jan',
      email: 'jan@example.com',
      content: 'Hello there',
      captcha_answer: '42',
      captcha_token: 'old-token',
      website: '',
    });

    // <div class="col-md-12"><div class="inside-sec"><div id="contact_message" class="success-msg">
    //   <i class="fa fa-paper-plane-o"></i> {msg}</div></div></div>
    const column = success().firstElementChild;
    expect(success().children).toHaveLength(1);
    expect(column?.className).toBe('col-md-12');
    expect(column?.children).toHaveLength(1);
    const inside = column?.firstElementChild;
    expect(inside?.className).toBe('inside-sec');
    const box = document.getElementById('contact_message');
    expect(box?.parentElement).toBe(inside);
    expect(box?.className).toBe('success-msg');
    expect(box?.childNodes).toHaveLength(2);
    expect(box?.firstElementChild?.tagName).toBe('I');
    expect(box?.firstElementChild?.className).toBe('fa fa-paper-plane-o');
    expect(box?.textContent).toBe(` ${SUCCESS}`);

    expect(messages().children).toHaveLength(0);
    expect(messages().hidden).toBe(true);
    expect(field('name').value).toBe('');
    expect(field('email').value).toBe('');
    expect(content().value).toBe('');
    expect(field('captcha').value).toBe('');
    expect(scroll).toHaveBeenCalledTimes(1);
    expect(button().disabled).toBe(false);
  });

  it('renders a 422 in order and replaces the challenge', async () => {
    fetchMock.mockResolvedValue(
      jsonResponse(422, {
        status: 'error',
        errors: [
          { field: 'captcha_answer', message: 'Really?' },
          { field: 'content', message: 'Write something.' },
        ],
        form_errors: ['Your result is incorrect. Have you tried WolframAlpha?'],
        captcha: { token: 'new-token', ...NEW },
      }),
    );
    fill({ content: 'Hello there', answer: '42' });
    submit();

    await vi.waitFor(() => {
      expect(alerts()).toEqual([
        'Your result is incorrect. Have you tried WolframAlpha?',
        'Write something.',
        'Really?',
      ]);
    });
    expect(describeTree(integral())).toEqual(describeTree(parsedIntegral(NEW)));
    expect(mathNamespaces()).toEqual(['http://www.w3.org/1998/Math/MathML']);
    expect(integral().dataset).toMatchObject({ d3: '17', d0: '2', lower: '2', upper: '4' });
    expect(field('captcha_token').value).toBe('new-token');
    expect(field('captcha').value).toBe('');
    expect(content().value).toBe('Hello there');
    expect(success().hidden).toBe(true);
    expect(button().disabled).toBe(false);

    // The next submission uses the new token.
    fetchMock.mockResolvedValue(jsonResponse(200, { status: 'ok', message: SUCCESS }));
    success().scrollIntoView = vi.fn();
    field('captcha').value = '7';
    submit();
    await vi.waitFor(() => {
      expect(success().hidden).toBe(false);
    });
    const [, request] = fetchMock.mock.calls[1] ?? [];
    expect(bodyOf(request)).toMatchObject({ captcha_token: 'new-token', captcha_answer: '7' });
    // A form reset keeps the token of the last challenge.
    expect(field('captcha_token').value).toBe('new-token');
  });

  it('shows the message of a 502 and replaces the challenge', async () => {
    fetchMock.mockResolvedValue(
      jsonResponse(502, { status: 'error', errors: [], form_errors: [MSG_NETWORK], captcha: { token: 't2', ...NEW } }),
    );
    fill({ content: 'Hello there', answer: '42' });
    submit();

    await vi.waitFor(() => {
      expect(alerts()).toEqual([MSG_NETWORK]);
    });
    expect(field('captcha_token').value).toBe('t2');
    expect(field('captcha').value).toBe('');
  });

  it('shows the message of a 429', async () => {
    fetchMock.mockResolvedValue(
      jsonResponse(429, { status: 'error', message: 'Too many messages. Please try again later.' }),
    );
    fill({ content: 'Hello there', answer: '42' });
    submit();

    await vi.waitFor(() => {
      expect(alerts()).toEqual(['Too many messages. Please try again later.']);
    });
    expect(field('captcha_token').value).toBe('old-token');
    expect(field('captcha').value).toBe('42');
  });

  it('shows the network message when fetch rejects', async () => {
    fetchMock.mockRejectedValue(new TypeError('Failed to fetch'));
    fill({ content: 'Hello there', answer: '42' });
    submit();

    await vi.waitFor(() => {
      expect(alerts()).toEqual([MSG_NETWORK]);
    });
    expect(button().disabled).toBe(false);
  });

  it('disables the button while the request is in flight', async () => {
    let resolve: (response: Response) => void = () => undefined;
    fetchMock.mockReturnValue(
      new Promise<Response>((done) => {
        resolve = done;
      }),
    );
    fill({ content: 'Hello there', answer: '42' });
    submit();

    expect(button().disabled).toBe(true);
    submit();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    success().scrollIntoView = vi.fn();
    resolve(jsonResponse(200, { status: 'ok', message: SUCCESS }));
    await vi.waitFor(() => {
      expect(button().disabled).toBe(false);
    });
    expect(success().hidden).toBe(false);
  });

  it('hides an earlier success message when a later submission fails', async () => {
    success().scrollIntoView = vi.fn();
    fetchMock.mockResolvedValue(jsonResponse(200, { status: 'ok', message: SUCCESS }));
    fill({ content: 'Hello there', answer: '42' });
    submit();
    await vi.waitFor(() => {
      expect(success().hidden).toBe(false);
    });

    fill({ content: 'abc', answer: '1' });
    submit();
    expect(success().hidden).toBe(true);
    expect(alerts()).toEqual(['Your message has to be at least 5 characters long']);
  });

  it('removes its listener on cleanup', () => {
    cleanup();
    fill({ content: '' });
    const event = new Event('submit', { cancelable: true });
    form().dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
    expect(alerts()).toEqual([]);
  });

  it('leaves an incomplete form alone', () => {
    cleanup();
    integral().remove();
    cleanup = init(document);
    const event = new Event('submit', { cancelable: true });
    form().dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
  });
});
