/**
 * DOM output of the contact form with the markup and texts of the original site (docs/rewrite/facts.md "Contact form
 * today"). Everything is built with DOM APIs and `textContent`; nothing is parsed from HTML strings (design §10).
 */
import type { Captcha } from './api';
import { FIELDS, type FieldError } from './validate';

/** Namespace of the MathML elements of the integral. */
export const MATHML_NS = 'http://www.w3.org/1998/Math/MathML';

function alert(document: Document, message: string): HTMLDivElement {
  const div = document.createElement('div');
  div.className = 'alert alert-danger';
  div.textContent = message;
  return div;
}

/**
 * Shows `<div class="alert alert-danger">msg</div>` per error in `messages`, replacing what was there: form
 * errors first, then field errors in field order (name, email, content, captcha answer).
 */
export function renderErrors(
  messages: HTMLElement,
  formErrors: readonly string[],
  fieldErrors: readonly FieldError[],
): void {
  const ordered = [...fieldErrors].sort((a, b) => FIELDS.indexOf(a.field) - FIELDS.indexOf(b.field));
  const document = messages.ownerDocument;
  messages.replaceChildren(
    ...formErrors.map((message) => alert(document, message)),
    ...ordered.map((error) => alert(document, error.message)),
  );
  messages.hidden = false;
}

/** Empties and hides the error area. */
export function clearErrors(messages: HTMLElement): void {
  messages.replaceChildren();
  messages.hidden = true;
}

/**
 * Fills `success` with the original site's flash message and shows it:
 * `<div class="col-md-12"><div class="inside-sec"><div id="contact_message" class="success-msg"><i class="fa
 * fa-paper-plane-o"></i> {msg}</div></div></div>`.
 */
export function renderSuccess(success: HTMLElement, message: string): void {
  const document = success.ownerDocument;
  const column = document.createElement('div');
  column.className = 'col-md-12';
  const inside = document.createElement('div');
  inside.className = 'inside-sec';
  const box = document.createElement('div');
  box.id = 'contact_message';
  box.className = 'success-msg';
  const icon = document.createElement('i');
  icon.className = 'fa fa-paper-plane-o';
  box.append(icon, document.createTextNode(` ${message}`));
  inside.append(box);
  column.append(inside);
  success.replaceChildren(column);
  success.hidden = false;
}

/** Hides the success message (a later submission failed). */
export function hideSuccess(success: HTMLElement): void {
  success.hidden = true;
  success.replaceChildren();
}

type MathNode = [name: string, children: readonly MathNode[] | string, attributes?: Readonly<Record<string, string>>];

function build(document: Document, [name, children, attributes]: MathNode): Element {
  const element = document.createElementNS(MATHML_NS, name);
  for (const [key, value] of Object.entries(attributes ?? {})) {
    element.setAttribute(key, value);
  }
  if (typeof children === 'string') {
    element.textContent = children;
  } else {
    element.append(...children.map((child) => build(document, child)));
  }
  return element;
}

/**
 * The integral exactly like `templates/partials/integral.html`:
 * `<math display="block"><mrow><msubsup><mo>∫</mo><mn>lower</mn><mn>upper</mn></msubsup><mo>(</mo><mn>d3</mn>
 * <msup><mi>x</mi><mn>3</mn></msup><mo>+</mo><mn>d0</mn><mo>)</mo><mspace width="0.3em"></mspace><mi>d</mi>
 * <mi>x</mi></mrow></math>`.
 */
function integral(captcha: Captcha): MathNode {
  return [
    'math',
    [
      [
        'mrow',
        [
          ['msubsup', [['mo', '∫'], ['mn', String(captcha.lower)], ['mn', String(captcha.upper)]]],
          ['mo', '('],
          ['mn', String(captcha.d3)],
          ['msup', [['mi', 'x'], ['mn', '3']]],
          ['mo', '+'],
          ['mn', String(captcha.d0)],
          ['mo', ')'],
          ['mspace', [], { width: '0.3em' }],
          ['mi', 'd'],
          ['mi', 'x'],
        ],
      ],
    ],
    { display: 'block' },
  ];
}

/**
 * Replaces the challenge: rebuilds the MathML inside `p.integral`, updates its `data-*` attributes and puts the
 * new token into the hidden `captcha_token` input (as value and default value, so a form reset keeps it).
 */
export function renderCaptcha(paragraph: HTMLElement, token: HTMLInputElement, captcha: Captcha): void {
  paragraph.setAttribute('data-d3', String(captcha.d3));
  paragraph.setAttribute('data-d0', String(captcha.d0));
  paragraph.setAttribute('data-lower', String(captcha.lower));
  paragraph.setAttribute('data-upper', String(captcha.upper));
  paragraph.replaceChildren(build(paragraph.ownerDocument, integral(captcha)));
  token.defaultValue = captcha.token;
  token.value = captcha.token;
}
