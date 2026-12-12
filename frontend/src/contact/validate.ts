/**
 * Client-side validation of the contact form, a mirror of the server's field table (design §7,
 * `src/domain/validation.rs`): same rules, same messages, same order. Like the server, every field is checked and
 * each field reports at most one error — the first rule it fails.
 */

/** The request body fields that can carry an error, in field order. */
export const FIELDS = ['name', 'email', 'content', 'captcha_answer'] as const;

/** A form field that can carry an error (JSON field name of the request body). */
export type Field = (typeof FIELDS)[number];

/** One field error, the same shape as in the server's `422` body. */
export interface FieldError {
  readonly field: Field;
  readonly message: string;
}

/** The validated fields as typed by the visitor (untrimmed). */
export interface ContactFields {
  readonly name: string;
  readonly email: string;
  readonly content: string;
  readonly captcha_answer: string;
}

/** Maximum length of the name, in Unicode scalar values. */
export const NAME_MAX_CHARS = 200;
/** Maximum length of the e-mail address, in Unicode scalar values. */
export const EMAIL_MAX_CHARS = 200;
/** Minimum length of the message, in Unicode scalar values. */
export const CONTENT_MIN_CHARS = 5;
/** Maximum length of the message, in Unicode scalar values. */
export const CONTENT_MAX_CHARS = 2000;
/** Largest accepted captcha answer. */
export const CAPTCHA_ANSWER_MAX = 999_999;

export const MSG_NAME_TOO_LONG = 'Name can have at most 200 characters.';
export const MSG_EMAIL_TOO_LONG = 'E-mail can have at most 200 characters.';
export const MSG_EMAIL_INVALID = 'Please enter a valid e-mail address.';
export const MSG_CONTENT_REQUIRED = 'Write something.';
export const MSG_CONTENT_TOO_SHORT = 'Your message has to be at least 5 characters long';
export const MSG_CONTENT_TOO_LONG = 'Your message can have at most 2000 characters.';
export const MSG_CAPTCHA_REQUIRED = 'Please calculate definite integral';
export const MSG_CAPTCHA_NOT_IN_RANGE = 'Really?';
export const MSG_INVALID_INPUT = 'Invalid form input data. Please try again.';

// Rust's `char::is_whitespace` (Unicode White_Space), which `str::trim` uses. JavaScript's `trim` and `\s` differ
// in two code points (they include U+FEFF and leave out U+0085), so the set is spelled out.
const WHITESPACE = '\\t\\n\\v\\f\\r \\u0085\\u00a0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000';
const TRIM = new RegExp(`^[${WHITESPACE}]+|[${WHITESPACE}]+$`, 'gu');
const HAS_WHITESPACE = new RegExp(`[${WHITESPACE}]`, 'u');
const ASCII_DIGITS = /^[0-9]+$/;

/** Trims leading and trailing whitespace exactly like Rust's `str::trim`. */
export function trim(value: string): string {
  return value.replace(TRIM, '');
}

/** Length in Unicode scalar values (code points), like Rust's `chars().count()`. */
export function charCount(value: string): number {
  // Code points are exactly what the server counts (spec: `[...str].length`), not graphemes.
  // eslint-disable-next-line @typescript-eslint/no-misused-spread
  return [...value].length;
}

/** `true` when `value` contains a control character (Unicode category Cc: U+0000–U+001F, U+007F–U+009F). */
function hasControl(value: string): boolean {
  for (const char of value) {
    const code = char.codePointAt(0) ?? 0;
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) {
      return true;
    }
  }
  return false;
}

/** Exactly one `@`, a non-empty local and domain part, no whitespace anywhere. */
function isPlausibleEmail(email: string): boolean {
  if (HAS_WHITESPACE.test(email)) {
    return false;
  }
  const parts = email.split('@');
  return parts.length === 2 && parts.every((part) => part !== '');
}

function checkName(name: string): string | null {
  if (hasControl(name)) return MSG_INVALID_INPUT;
  if (charCount(name) > NAME_MAX_CHARS) return MSG_NAME_TOO_LONG;
  return null;
}

function checkEmail(email: string): string | null {
  if (hasControl(email)) return MSG_INVALID_INPUT;
  if (charCount(email) > EMAIL_MAX_CHARS) return MSG_EMAIL_TOO_LONG;
  if (email !== '' && !isPlausibleEmail(email)) return MSG_EMAIL_INVALID;
  return null;
}

function checkContent(content: string): string | null {
  const length = charCount(content);
  if (length === 0) return MSG_CONTENT_REQUIRED;
  if (length < CONTENT_MIN_CHARS) return MSG_CONTENT_TOO_SHORT;
  if (length > CONTENT_MAX_CHARS) return MSG_CONTENT_TOO_LONG;
  return null;
}

/** ASCII digits only (no sign, no inner spaces, no decimal point), value at most 999999; leading zeros are fine. */
function checkCaptchaAnswer(answer: string): string | null {
  if (answer === '') return MSG_CAPTCHA_REQUIRED;
  if (!ASCII_DIGITS.test(answer) || Number(answer) > CAPTCHA_ANSWER_MAX) return MSG_CAPTCHA_NOT_IN_RANGE;
  return null;
}

/**
 * Trims every field and validates it. Returns every field error found, in field order (name, email, content,
 * captcha answer), at most one per field; an empty array means the input is valid.
 */
export function validate(input: ContactFields): FieldError[] {
  const checks: readonly [Field, string | null][] = [
    ['name', checkName(trim(input.name))],
    ['email', checkEmail(trim(input.email))],
    ['content', checkContent(trim(input.content))],
    ['captcha_answer', checkCaptchaAnswer(trim(input.captcha_answer))],
  ];
  const errors: FieldError[] = [];
  for (const [field, message] of checks) {
    if (message !== null) {
      errors.push({ field, message });
    }
  }
  return errors;
}
