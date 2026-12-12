/**
 * Client of the contact API `POST /api/v1/contact` (design §7). Response bodies are checked at runtime with type
 * guards, so a proxy error page or an unexpected body ends up as a plain failure message, never as a crash.
 */
import { FIELDS, type Field, type FieldError } from './validate';

/** The API endpoint. */
export const CONTACT_URL = '/api/v1/contact';

/** Shown when the request fails without a usable answer from the server (network error, proxy error page …). */
export const MSG_NETWORK = 'Could not send message to Tomas. Please try to contact him via email.';

/** The request body: all strings, untrimmed (the server trims). */
export interface ContactPayload {
  readonly name: string;
  readonly email: string;
  readonly content: string;
  readonly captcha_answer: string;
  readonly captcha_token: string;
  /** The honeypot; empty unless a bot filled it in. */
  readonly website: string;
}

/** A captcha challenge: ∫ from `lower` to `upper` of (`d3`·x³ + `d0`) dx, signed by `token`. */
export interface Captcha {
  readonly token: string;
  readonly d3: number;
  readonly d0: number;
  readonly lower: number;
  readonly upper: number;
}

/** Outcome of a submission. */
export type ContactResult =
  /** `200`: the message was accepted. */
  | { readonly kind: 'success'; readonly message: string }
  /** `422` / `502`: errors to show and a fresh challenge that replaces the old one. */
  | {
      readonly kind: 'rejected';
      readonly errors: readonly FieldError[];
      readonly formErrors: readonly string[];
      readonly captcha: Captcha;
    }
  /** Anything else (`429`, other `4xx`, network error, unexpected body): one message to show. */
  | { readonly kind: 'failed'; readonly message: string };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isField(value: unknown): value is Field {
  return FIELDS.some((field) => field === value);
}

function isFieldError(value: unknown): value is FieldError {
  return isRecord(value) && isField(value['field']) && typeof value['message'] === 'string';
}

function isCount(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
}

function isCaptcha(value: unknown): value is Captcha {
  return (
    isRecord(value) &&
    typeof value['token'] === 'string' &&
    value['token'] !== '' &&
    isCount(value['d3']) &&
    isCount(value['d0']) &&
    isCount(value['lower']) &&
    isCount(value['upper'])
  );
}

function isStringArray(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === 'string');
}

function isFieldErrorArray(value: unknown): value is FieldError[] {
  return Array.isArray(value) && value.every(isFieldError);
}

/** `{"status": <status>, "message": "…"}` → the message, otherwise `null`. */
function messageOf(body: unknown, status: 'ok' | 'error'): string | null {
  if (isRecord(body) && body['status'] === status && typeof body['message'] === 'string') {
    return body['message'];
  }
  return null;
}

/** Reads the response body as JSON; `null` when it is not JSON. */
async function readJson(response: Response): Promise<unknown> {
  try {
    const body: unknown = await response.json();
    return body;
  } catch {
    return null;
  }
}

/** Maps a status code and its parsed body to a result. */
export function parseResponse(status: number, body: unknown): ContactResult {
  if (status === 200) {
    const message = messageOf(body, 'ok');
    return message === null ? { kind: 'failed', message: MSG_NETWORK } : { kind: 'success', message };
  }
  if (status === 422 || status === 502) {
    if (
      isRecord(body) &&
      body['status'] === 'error' &&
      isFieldErrorArray(body['errors']) &&
      isStringArray(body['form_errors']) &&
      isCaptcha(body['captcha'])
    ) {
      return { kind: 'rejected', errors: body['errors'], formErrors: body['form_errors'], captcha: body['captcha'] };
    }
    return { kind: 'failed', message: MSG_NETWORK };
  }
  // 429 and the other 4xx carry {"status":"error","message":"…"}; anything else gets the generic message.
  const message = status >= 400 && status < 500 ? messageOf(body, 'error') : null;
  return { kind: 'failed', message: message ?? MSG_NETWORK };
}

/** Sends the form to the API and returns what to show. Never rejects. */
export async function submitContact(payload: ContactPayload): Promise<ContactResult> {
  let response: Response;
  try {
    response = await fetch(CONTACT_URL, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      credentials: 'same-origin',
      body: JSON.stringify(payload),
    });
  } catch {
    return { kind: 'failed', message: MSG_NETWORK };
  }
  return parseResponse(response.status, await readJson(response));
}
