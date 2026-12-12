import type { APIRequestContext, Page } from '@playwright/test';
import { CONTACT_API, MOCK_DISCORD, expect, test } from './fixtures.js';

// The contact flow end to end (design.md §7, §8.4, §8.5): the real captcha is solved from the page, the message
// travels through the production image to the mock Discord webhook.

const SUCCESS = 'Wonderful job! Thank You. Your Message has been submitted and I will respond ASAP!';
const WRONG = 'Your result is incorrect. Have you tried WolframAlpha?';
const EXPIRED = 'Your challenge has expired. Please solve the new one.';

/** A token younger than 3 s is rejected as too fresh (§7 step 6); wait a bit longer than that. */
const MIN_TOKEN_AGE_MS = 3_500;

/** One delivered webhook call as recorded by e2e/mock-discord. */
interface RecordedMessage {
  received_at: string;
  body: { username?: string; content?: string; allowed_mentions?: { parse?: unknown } } | string;
}

interface Challenge {
  d3: number;
  d0: number;
  lower: number;
  upper: number;
  token: string;
}

// The API answers 422 on purpose in several tests, and Chromium logs every 4xx response as a console error.
test.use({ expectedConsoleErrors: [/Failed to load resource: the server responded with a status of 422/] });

async function messages(request: APIRequestContext): Promise<RecordedMessage[]> {
  const response = await request.get(`${MOCK_DISCORD}/messages`);
  expect(response.ok()).toBe(true);
  return (await response.json()) as RecordedMessage[];
}

/** The challenge currently on the page (the `data-*` attributes of `p.integral` and the hidden token). */
async function challenge(page: Page): Promise<Challenge> {
  const integral = page.locator('p.integral');
  const number = async (name: string): Promise<number> => {
    const value = Number((await integral.getAttribute(`data-${name}`)) ?? 'NaN');
    expect(Number.isInteger(value), `data-${name} is an integer`).toBe(true);
    return value;
  };
  return {
    d3: await number('d3'),
    d0: await number('d0'),
    lower: await number('lower'),
    upper: await number('upper'),
    token: await page.locator('input[name="captcha_token"]').inputValue(),
  };
}

/** ∫ from lower to upper of (d3·x³ + d0) dx. */
function solve({ d3, d0, lower, upper }: Challenge): number {
  return (d3 * (upper ** 4 - lower ** 4)) / 4 + d0 * (upper - lower);
}

/** Opens /contact and returns the time it was loaded (for the minimum token age). */
async function openContact(page: Page): Promise<number> {
  await page.goto('/contact');
  await expect(page.locator('#contact_form_main')).toBeVisible();
  return Date.now();
}

/** Waits until the token rendered at `loadedAt` is old enough to be accepted. */
async function waitForTokenAge(page: Page, loadedAt: number): Promise<void> {
  const remaining = loadedAt + MIN_TOKEN_AGE_MS - Date.now();
  if (remaining > 0) await page.waitForTimeout(remaining);
}

async function fill(page: Page, fields: { name?: string; email?: string; content?: string; answer: string }) {
  if (fields.name !== undefined) await page.locator('#contact_form_main_name').fill(fields.name);
  if (fields.email !== undefined) await page.locator('#contact_form_main_email').fill(fields.email);
  if (fields.content !== undefined) await page.locator('#contact_form_main_content').fill(fields.content);
  await page.locator('#contact_form_main_captcha').fill(fields.answer);
}

/** Clicks SEND MESSAGE and returns the API response. */
async function send(page: Page) {
  const response = page.waitForResponse((r) => new URL(r.url()).pathname === CONTACT_API);
  await page.locator('#contact_form_main_button').click();
  return response;
}

test.beforeEach(async ({ request }) => {
  const response = await request.delete(`${MOCK_DISCORD}/messages`);
  expect(response.status()).toBe(204);
});

test('wrong answer shows the WolframAlpha error and a new challenge', async ({ page }) => {
  const loadedAt = await openContact(page);
  const before = await challenge(page);
  await fill(page, { name: 'My awesome name', content: 'This is my message', answer: '6666' });
  await waitForTokenAge(page, loadedAt);

  const response = await send(page);
  expect(response.status()).toBe(422);
  await expect(page.locator('#contact_form_messages .alert-danger')).toHaveText([WRONG]);

  const after = await challenge(page);
  expect(after.token).not.toBe(before.token);
  expect(after.token).toMatch(/^v1\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$/);
  await expect(page.locator('#contact_form_main_captcha')).toHaveValue('');
  // The rebuilt MathML shows the new numbers.
  await expect(page.locator('p.integral math')).toContainText(`${after.d3}`);
});

test('empty message is rejected in the browser without calling the API', async ({ page }) => {
  await openContact(page);
  await fill(page, { name: 'My awesome name', content: '', answer: '1234' });

  const apiCall = page
    .waitForRequest((r) => new URL(r.url()).pathname === CONTACT_API, { timeout: 1_500 })
    .then(
      () => true,
      () => false,
    );
  await page.locator('#contact_form_main_button').click();

  await expect(page.locator('#contact_form_messages .alert-danger')).toContainText(['Write something.']);
  expect(await apiCall, 'no request to the contact API').toBe(false);
});

test('a solved captcha delivers the message to Discord', async ({ page, request }) => {
  const name = `E2E Tester ${Date.now()}`;
  const email = 'e2e-tester@example.com';
  const content = 'Hello from the Playwright suite.\nSecond line @everyone.';

  const loadedAt = await openContact(page);
  const answer = solve(await challenge(page));
  await fill(page, { name, email, content, answer: String(answer) });
  await waitForTokenAge(page, loadedAt);

  const response = await send(page);
  expect(response.status()).toBe(200);
  const success = page.locator('#contact_success #contact_message');
  await expect(success).toBeVisible();
  await expect(success).toHaveText(SUCCESS);
  await expect(page.locator('#contact_form_messages .alert-danger')).toHaveCount(0);
  // The form is reset after a success.
  await expect(page.locator('#contact_form_main_content')).toHaveValue('');

  await expect.poll(async () => (await messages(request)).length).toBe(1);
  const [message] = await messages(request);
  const body = message?.body;
  if (body === undefined || typeof body === 'string') throw new Error(`webhook body is not JSON: ${body}`);
  expect(body.username).toBe('kozak.in BOT');
  expect(body.content).toContain(name);
  expect(body.content).toContain(email);
  expect(body.content).toContain(content);
  expect(body.allowed_mentions?.parse).toEqual([]);
});

test('a filled honeypot looks like success but sends nothing', async ({ page, request }) => {
  const loadedAt = await openContact(page);
  const answer = solve(await challenge(page));
  await fill(page, { name: 'Spam Bot', content: 'Buy cheap things now!', answer: String(answer) });
  // A bot fills every input it finds; people never see the field.
  await page.locator('input[name="website"]').evaluate((input: HTMLInputElement) => {
    input.value = 'https://spam.example';
  });
  await waitForTokenAge(page, loadedAt);

  const response = await send(page);
  expect(response.status()).toBe(200);
  await expect(page.locator('#contact_success #contact_message')).toHaveText(SUCCESS);

  // Give a (wrong) delivery time to arrive before asserting there is none.
  await page.waitForTimeout(500);
  expect(await messages(request)).toEqual([]);
});

test('a replayed request is rejected as expired', async ({ page, request }) => {
  const loadedAt = await openContact(page);
  await fill(page, { name: 'Replay', content: 'Trying the same token twice', answer: '6666' });
  await waitForTokenAge(page, loadedAt);

  const sent = page.waitForRequest((r) => new URL(r.url()).pathname === CONTACT_API && r.method() === 'POST');
  const response = await send(page);
  expect(response.status()).toBe(422);
  const body = (await sent).postDataJSON() as Record<string, string>;
  expect(body.captcha_token).toMatch(/^v1\./);

  const replay = await request.post(CONTACT_API, { data: body });
  expect(replay.status()).toBe(422);
  const json = (await replay.json()) as { status: string; form_errors: string[]; captcha: Challenge };
  expect(json.status).toBe('error');
  expect(json.form_errors).toEqual([EXPIRED]);
  expect(json.captcha.token).not.toBe(body.captcha_token);
  expect(await messages(request)).toEqual([]);
});
