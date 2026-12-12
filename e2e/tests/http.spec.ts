import type { APIResponse } from '@playwright/test';
import { CLIENT_IP_HEADER, CONTACT_API, expect, test } from './fixtures.js';

// HTTP surface of the production image, checked with the request fixture only (design.md §6, §7, §8.1, §8.3).
// The responses do not depend on the viewport, so this runs in the desktop project only.

test.beforeEach(({}, testInfo) => {
  test.skip(testInfo.project.name !== 'desktop', 'viewport independent; runs once');
});

/** §8.1, verbatim. */
const SECURITY_HEADERS: Record<string, string> = {
  'content-security-policy':
    "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' https://imageshack.com " +
    'https://imagizer.imageshack.com https://64.media.tumblr.com https://66.media.tumblr.com; ' +
    "font-src 'self'; connect-src 'self'; frame-src https://www.youtube-nocookie.com; form-action 'self'; " +
    "base-uri 'none'; frame-ancestors 'none'; manifest-src 'self'",
  'strict-transport-security': 'max-age=31536000; includeSubDomains',
  'x-content-type-options': 'nosniff',
  'x-frame-options': 'DENY',
  'referrer-policy': 'strict-origin-when-cross-origin',
  'permissions-policy': 'camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()',
  'cross-origin-opener-policy': 'same-origin',
  'cross-origin-resource-policy': 'same-origin',
};

function expectSecurityHeaders(response: APIResponse): void {
  const headers = response.headers();
  for (const [name, value] of Object.entries(SECURITY_HEADERS)) {
    expect(headers[name], `${name} on ${response.url()}`).toBe(value);
  }
  expect(headers['server'], `no Server header on ${response.url()}`).toBeUndefined();
  expect(headers['x-powered-by'], `no X-Powered-By header on ${response.url()}`).toBeUndefined();
  expect(headers['set-cookie'], `no cookies on ${response.url()}`).toBeUndefined();
}

/** The public origin the app was started with (PUBLIC_BASE_URL equals BASE_URL in the e2e stack). */
function origin(baseURL: string | undefined): string {
  return new URL(baseURL ?? 'http://localhost:8080').origin;
}

test('homepage carries the security headers', async ({ request }) => {
  const response = await request.get('/');
  expect(response.status()).toBe(200);
  expect(response.headers()['content-type']).toMatch(/^text\/html/);
  expect(response.headers()['cache-control']).toBe('no-cache');
  expectSecurityHeaders(response);
});

test('assets carry the security headers', async ({ request }) => {
  const response = await request.get('/assets/css/main.css');
  expect(response.status()).toBe(200);
  expect(response.headers()['content-type']).toBe('text/css; charset=utf-8');
  expect(response.headers()['etag']).toMatch(/^"[0-9a-f]{16}"$/);
  expectSecurityHeaders(response);
});

test('unknown page is the 404 error page with the security headers', async ({ request }) => {
  const response = await request.get('/nope');
  expect(response.status()).toBe(404);
  expect(response.headers()['content-type']).toMatch(/^text\/html/);
  const html = await response.text();
  expect(html).toContain('This page has been stolen!');
  expect(html).toContain('Go To Homepage');
  expectSecurityHeaders(response);
});

test('contact API rejects a non-JSON body with 415', async ({ request }) => {
  const response = await request.post(CONTACT_API, {
    headers: { 'Content-Type': 'text/plain' },
    data: 'hello',
  });
  expect(response.status()).toBe(415);
  expect(await response.json()).toEqual({ status: 'error', message: 'Unsupported content type.' });
  expect(response.headers()['cache-control']).toBe('no-store');
  expectSecurityHeaders(response);
});

test('contact API rejects a cross-origin request with 403', async ({ request }) => {
  const response = await request.post(CONTACT_API, {
    headers: { Origin: 'https://evil.example' },
    data: {},
  });
  expect(response.status()).toBe(403);
  expect(await response.json()).toEqual({ status: 'error', message: 'Forbidden.' });
  expectSecurityHeaders(response);
});

test('contact API rate-limits one client IP after 5 requests', async ({ request }) => {
  // A fixed IP of its own; every other test gets a unique one from the fixture.
  const headers = {
    [CLIENT_IP_HEADER]: `192.0.2.${Math.floor(Math.random() * 250) + 1}`,
    'Content-Type': 'text/plain',
  };
  for (let i = 0; i < 5; i += 1) {
    const response = await request.post(CONTACT_API, { headers, data: 'x' });
    expect(response.status(), `request ${i + 1}`).toBe(415);
  }
  const limited = await request.post(CONTACT_API, { headers, data: 'x' });
  expect(limited.status()).toBe(429);
  expect(Number(limited.headers()['retry-after'])).toBeGreaterThan(0);
  expect(await limited.json()).toEqual({
    status: 'error',
    message: 'Too many messages. Please try again later.',
  });
  expectSecurityHeaders(limited);
});

test('/speeches redirects to /talks', async ({ request }) => {
  const response = await request.get('/speeches', { maxRedirects: 0 });
  expect(response.status()).toBe(301);
  expect(response.headers()['location']).toBe('/talks');
});

test('trailing slash redirects to the path without it', async ({ request }) => {
  const response = await request.get('/resume/', { maxRedirects: 0 });
  expect(response.status()).toBe(301);
  expect(response.headers()['location']).toBe('/resume');
});

test('/metrics is not served on the public port', async ({ request }) => {
  const response = await request.get('/metrics');
  expect(response.status()).toBe(404);
});

test('thesis PDF is served', async ({ request }) => {
  const response = await request.get('/files/dp.pdf');
  expect(response.status()).toBe(200);
  expect(response.headers()['content-type']).toBe('application/pdf');
  const body = await response.body();
  expect(body.subarray(0, 5).toString('latin1')).toBe('%PDF-');
});

test('robots.txt', async ({ request, baseURL }) => {
  const response = await request.get('/robots.txt');
  expect(response.status()).toBe(200);
  expect(response.headers()['content-type']).toBe('text/plain; charset=utf-8');
  expect(await response.text()).toBe(`User-agent: *\nAllow: /\nSitemap: ${origin(baseURL)}/sitemap.xml\n`);
});

test('sitemap.xml lists every page', async ({ request, baseURL }) => {
  const response = await request.get('/sitemap.xml');
  expect(response.status()).toBe(200);
  expect(response.headers()['content-type']).toMatch(/^application\/xml/);
  const xml = await response.text();
  expect(xml).toContain('<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">');
  const locs = [...xml.matchAll(/<loc>([^<]*)<\/loc>/g)].map((m) => m[1]);
  const base = origin(baseURL);
  expect(locs).toEqual([base, `${base}/resume`, `${base}/contact`, `${base}/my-setup`, `${base}/talks`]);
});
