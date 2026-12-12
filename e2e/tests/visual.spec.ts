import type { Locator, Page } from '@playwright/test';

import { expect, test } from './fixtures.js';

// Visual regression against baselines captured from the production site before the rewrite
// (design.md §11.5). Baselines: `make visual-baseline`; compare: `make visual`. Tagged @visual: `make e2e` runs the
// functional suite only (--grep-invert @visual), `make visual` only these.
//
// The shared fixture answers the third-party requests locally (YouTube, hotlinked GIFs; both masked) and fails the
// test on any other external request, console error or CSP violation, so the comparison never depends on the
// internet. Never update the baselines from the Rust app: they are the proof that the look did not change.

const PAGES = [
  { path: '/', name: 'home' },
  { path: '/resume', name: 'resume' },
  { path: '/contact', name: 'contact' },
  { path: '/my-setup', name: 'my-setup' },
  { path: '/talks', name: 'talks' },
  { path: '/this-page-does-not-exist', name: 'not-found', status: 404 },
] as const satisfies readonly { path: string; name: string; status?: number }[];

/**
 * Regions whose content changes over time or comes from third parties. The selectors
 * exist in both the original and the Rust markup.
 */
function dynamicRegions(page: Page): Locator[] {
  const infoRow = (label: string): Locator =>
    page
      .locator('.personal-info li')
      .filter({ has: page.locator('span', { hasText: new RegExp(`^\\s*${label}\\s*$`) }) });

  return [
    infoRow('Age'),
    infoRow('Experience'),
    // "© {year} Tomas Kozak."
    page.locator('.rights p'),
    // YouTube embeds on /talks.
    page.locator('iframe'),
    // Hotlinked GIFs in the collapsed skill rows on /resume.
    page.locator('img.skill-gif'),
    // Random captcha formula on /contact (MathJax output inside the first <p>).
    page
      .locator('li')
      .filter({ has: page.locator('#contact_form_main_captcha') })
      .locator(':scope > p')
      .first(),
  ];
}

for (const entry of PAGES) {
  const { path, name } = entry;
  const status = 'status' in entry ? entry.status : 200;

  test.describe(name, () => {
    // The 404 page is supposed to answer 404; the fixture must not count that as a failed request.
    if (status !== 200) test.use({ expectedErrorPaths: [path] });

    test('looks like the baseline', { tag: '@visual' }, async ({ page }) => {
      const response = await page.goto(path, { waitUntil: 'networkidle' });
      expect(response?.status()).toBe(status);
      await page.evaluate(async () => {
        await document.fonts.ready;
      });

      // The "Tomas is live on Twitch!" banner shifts the whole layout and cannot be
      // masked; a baseline taken during a stream would be wrong.
      await expect(page.locator('#live')).toHaveCount(0);

      await expect(page).toHaveScreenshot(`${name}.png`, {
        fullPage: true,
        mask: dynamicRegions(page),
      });
    });
  });
}
