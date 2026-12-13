/**
 * The contact form (design §7, §10): validates in the browser like the server, submits JSON to the API and shows
 * errors or the success message in the original site's markup. After every rejected submission (422/502) the challenge
 * is replaced by the fresh one from the response, because the old token is spent.
 */
import type { Cleanup } from '../collapse';
import { type ContactPayload, submitContact } from './api';
import { clearErrors, hideSuccess, renderCaptcha, renderErrors, renderSuccess } from './render';
import { validate } from './validate';

/** The form. */
export const FORM_SELECTOR = '#contact_form_main';

/** Everything the form needs; `init` does nothing when a part is missing. */
interface Elements {
  readonly form: HTMLFormElement;
  readonly messages: HTMLElement;
  readonly success: HTMLElement;
  readonly integral: HTMLElement;
  readonly name: HTMLInputElement;
  readonly email: HTMLInputElement;
  readonly content: HTMLTextAreaElement;
  readonly answer: HTMLInputElement;
  readonly token: HTMLInputElement;
  readonly website: HTMLInputElement;
  readonly button: HTMLInputElement | HTMLButtonElement;
}

function find(root: ParentNode): Elements | null {
  const form = root.querySelector(FORM_SELECTOR);
  if (!(form instanceof HTMLFormElement)) return null;
  const input = (name: string): HTMLInputElement | null => {
    const element = form.querySelector(`input[name="${name}"]`);
    return element instanceof HTMLInputElement ? element : null;
  };
  const messages = form.querySelector('#contact_form_messages');
  const success = form.ownerDocument.getElementById('contact_success');
  const integral = form.querySelector('p.integral');
  const content = form.querySelector('textarea[name="content"]');
  const button = form.querySelector('[type="submit"]');
  const name = input('name');
  const email = input('email');
  const answer = input('captcha');
  const token = input('captcha_token');
  const website = input('website');
  if (
    !(messages instanceof HTMLElement) ||
    success === null ||
    !(integral instanceof HTMLElement) ||
    !(content instanceof HTMLTextAreaElement) ||
    !(button instanceof HTMLInputElement || button instanceof HTMLButtonElement) ||
    name === null ||
    email === null ||
    answer === null ||
    token === null ||
    website === null
  ) {
    return null;
  }
  return { form, messages, success, integral, name, email, content, answer, token, website, button };
}

function payloadOf(elements: Elements): ContactPayload {
  return {
    name: elements.name.value,
    email: elements.email.value,
    content: elements.content.value,
    captcha_answer: elements.answer.value,
    captcha_token: elements.token.value,
    website: elements.website.value,
  };
}

/** Validates, sends and renders one submission. */
async function submit(elements: Elements): Promise<void> {
  const { form, messages, success, button } = elements;
  const payload = payloadOf(elements);
  const errors = validate(payload);
  if (errors.length > 0) {
    hideSuccess(success);
    renderErrors(messages, [], errors);
    return;
  }

  button.disabled = true;
  try {
    const result = await submitContact(payload);
    switch (result.kind) {
      case 'success':
        clearErrors(messages);
        renderSuccess(success, result.message);
        form.reset();
        success.scrollIntoView({ behavior: 'smooth', block: 'start' });
        break;
      case 'rejected':
        hideSuccess(success);
        renderErrors(messages, result.formErrors, result.errors);
        renderCaptcha(elements.integral, elements.token, result.captcha);
        elements.answer.value = '';
        break;
      case 'failed':
        hideSuccess(success);
        renderErrors(messages, [result.message], []);
        break;
    }
  } finally {
    button.disabled = false;
  }
}

/**
 * Takes over the contact form under `root`: submissions go to the API instead of a page load. Returns a function
 * that removes the listener again. Does nothing when the form (or a part of it) is missing.
 */
export function init(root: ParentNode): Cleanup {
  const elements = find(root);
  if (elements === null) {
    return () => undefined;
  }
  let inFlight = false;
  const onSubmit = (event: Event): void => {
    event.preventDefault();
    if (inFlight) return;
    inFlight = true;
    void submit(elements).finally(() => {
      inFlight = false;
    });
  };
  elements.form.addEventListener('submit', onSubmit);
  return () => {
    elements.form.removeEventListener('submit', onSubmit);
  };
}
