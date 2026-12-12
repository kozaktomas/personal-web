import { expect, test as base, type Locator, type Page, type Request, type TestInfo } from '@playwright/test';

/**
 * Shared fixtures of the functional e2e suite (design.md §11.4).
 *
 * `page` is wrapped so that a test fails on any browser console error, uncaught page error, failed request or
 * HTTP error response from the app origin, and any Content-Security-Policy violation. Requests to third-party
 * hosts the site legitimately embeds (YouTube player, hotlinked GIFs) are answered locally, so the suite never
 * depends on the internet; a request to any other host fails the test.
 *
 * Every test also gets its own client IP in the `X-E2E-Client-IP` header (the e2e stack sets
 * `TRUSTED_CLIENT_IP_HEADER` to it), so the contact API's per-IP rate limit (§8.3: 5 requests / 15 min) never
 * leaks from one test into the next. Tests that exercise the limit itself send a fixed IP explicitly.
 */

/** Header the e2e stack trusts as the client IP (`TRUSTED_CLIENT_IP_HEADER` in docker-compose.e2e.yml). */
export const CLIENT_IP_HEADER = 'X-E2E-Client-IP';

/** Path of the contact API (§7). */
export const CONTACT_API = '/api/v1/contact';

/** The mock Discord webhook (docker-compose.e2e.yml); not configurable because the stack publishes it there. */
export const MOCK_DISCORD = process.env.MOCK_DISCORD_URL ?? 'http://localhost:3000';

/** Third-party hosts the pages reference (CSP img-src / frame-src of §8.1). */
const EXTERNAL_HOSTS = new Set([
  'www.youtube-nocookie.com',
  'imageshack.com',
  'imagizer.imageshack.com',
  '64.media.tumblr.com',
  '66.media.tumblr.com',
]);

/** A transparent 1×1 GIF, the stand-in for every hotlinked image. */
const PIXEL_GIF = Buffer.from('R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7', 'base64');

/**
 * A console error the test expects, matched against the message text. Chromium logs every 4xx/5xx response
 * as "Failed to load resource: the server responded with a status of …", e.g. the contact API's 422.
 */
export type ExpectedConsoleError = RegExp;

interface Options {
  /** Console errors that do not fail the test (default: none). */
  expectedConsoleErrors: ExpectedConsoleError[];
  /**
   * Paths on the app origin whose HTTP error status is the point of the test, e.g. the 404 page (default: none).
   * Their ≥ 400 response and Chromium's matching "Failed to load resource" console error do not fail the test.
   */
  expectedErrorPaths: string[];
}

interface Fixtures {
  /** The unique client IP of this test (also sent as {@link CLIENT_IP_HEADER} by `page` and `request`). */
  clientIp: string;
}

declare global {
  interface Window {
    /** CSP violations recorded by the init script of the `page` fixture. */
    __cspViolations?: { directive: string; blockedURI: string; sourceFile: string }[];
  }
}

let ipCounter = 0;

/**
 * A client IP that no other test of this run uses: 10.<worker>.<n>.<n> with a random second octet so that two
 * consecutive runs against the same (still running) stack do not share keys either.
 */
function uniqueIp(testInfo: TestInfo): string {
  ipCounter += 1;
  const run = Math.floor(Math.random() * 200) + 20;
  return `10.${run}.${testInfo.workerIndex % 250}.${(ipCounter % 250) + 1}`;
}

function describe(request: Request): string {
  return `${request.method()} ${request.url()}`;
}

/** Records every problem of `page` into `problems`. */
function watch(
  page: Page,
  appOrigin: string,
  expectedConsoleErrors: RegExp[],
  expectedErrorPaths: string[],
  problems: string[],
): void {
  const isExpectedError = (raw: string): boolean => {
    const url = new URL(raw);
    return url.origin === appOrigin && expectedErrorPaths.includes(url.pathname);
  };
  page.on('console', (message) => {
    if (message.type() !== 'error') return;
    const text = message.text();
    if (expectedConsoleErrors.some((pattern) => pattern.test(text))) return;
    const source = message.location().url;
    if (text.startsWith('Failed to load resource:') && source !== '' && isExpectedError(source)) return;
    problems.push(`console error: ${text} (${message.location().url})`);
  });
  page.on('pageerror', (error) => {
    problems.push(`page error: ${error.message}`);
  });
  page.on('requestfailed', (request) => {
    if (new URL(request.url()).origin !== appOrigin) return;
    problems.push(`request failed: ${describe(request)} (${request.failure()?.errorText ?? 'unknown'})`);
  });
  page.on('response', (response) => {
    const url = new URL(response.url());
    // The contact API answers 4xx by design (validation, captcha); the contact tests assert those themselves.
    if (url.origin !== appOrigin || url.pathname.startsWith('/api/') || isExpectedError(response.url())) return;
    if (response.status() >= 400) {
      problems.push(`HTTP ${response.status()}: ${describe(response.request())}`);
    }
  });
}

export const test = base.extend<Options & Fixtures>({
  expectedConsoleErrors: [[], { option: true }],
  expectedErrorPaths: [[], { option: true }],

  clientIp: async ({}, use, testInfo) => {
    await use(uniqueIp(testInfo));
  },

  extraHTTPHeaders: async ({ extraHTTPHeaders, clientIp }, use) => {
    await use({ ...extraHTTPHeaders, [CLIENT_IP_HEADER]: clientIp });
  },

  page: async ({ page, baseURL, expectedConsoleErrors, expectedErrorPaths }, use) => {
    const appOrigin = new URL(baseURL ?? 'http://localhost:8080').origin;
    const problems: string[] = [];

    await page.addInitScript(() => {
      window.__cspViolations = [];
      document.addEventListener('securitypolicyviolation', (event) => {
        window.__cspViolations?.push({
          directive: event.effectiveDirective,
          blockedURI: event.blockedURI,
          sourceFile: event.sourceFile,
        });
      });
    });

    await page.route(
      (url) => url.origin !== appOrigin,
      async (route) => {
        const request = route.request();
        const host = new URL(request.url()).hostname;
        if (!EXTERNAL_HOSTS.has(host)) {
          problems.push(`unexpected external request: ${describe(request)}`);
          await route.abort('blockedbyclient');
          return;
        }
        if (request.resourceType() === 'image') {
          await route.fulfill({ status: 200, contentType: 'image/gif', body: PIXEL_GIF });
        } else {
          await route.fulfill({ status: 204 });
        }
      },
    );

    watch(page, appOrigin, expectedConsoleErrors, expectedErrorPaths, problems);

    await use(page);

    if (!page.isClosed() && new URL(page.url()).origin === appOrigin) {
      const violations = await page.evaluate(() => window.__cspViolations ?? []);
      for (const v of violations) {
        problems.push(`CSP violation: ${v.directive} blocked ${v.blockedURI} (${v.sourceFile})`);
      }
    }
    expect(problems, 'console errors, page errors, failed requests or CSP violations').toEqual([]);
  },
});

export { expect };

/** Opens the collapsed navigation on narrow viewports (the MENU button is hidden on desktop). */
export async function openNavIfCollapsed(page: Page): Promise<void> {
  const toggle = page.locator('button.navbar-toggle');
  if (await toggle.isVisible()) {
    await toggle.click();
    await expect(page.locator('#nav-tabis')).toHaveClass(/\bin\b/);
  }
}

/**
 * A main navigation link by its text. Matched on the text content, not the accessible name: the icon font's
 * CSS `content` glyph becomes part of the name, and `getByRole` skips the links while the mobile menu is closed.
 */
export function navLink(page: Page, label: string): Locator {
  return page.locator('#nav-tabis a', { hasText: new RegExp(`^\\s*${label}\\s*$`) });
}

/** Clicks a main navigation link by its text, opening the mobile menu first when needed. */
export async function clickNav(page: Page, label: string): Promise<void> {
  await openNavIfCollapsed(page);
  await navLink(page, label).click();
}
