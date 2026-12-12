import { expect, test, type Locator, type Page } from '@playwright/test';

// Visual regression against baselines captured from the PHP production site
// (design.md §11.5). Baselines: `make visual-baseline`; compare: `make visual`. Tagged @visual: `make e2e` skips
// these with --grep-invert @visual until the visual task enables them.

const PAGES = [
  { path: '/', name: 'home' },
  { path: '/resume', name: 'resume' },
  { path: '/contact', name: 'contact' },
  { path: '/my-setup', name: 'my-setup' },
  { path: '/talks', name: 'talks' },
  { path: '/this-page-does-not-exist', name: 'not-found' },
] as const;

/**
 * Regions whose content changes over time or comes from third parties. The selectors
 * exist in both the PHP and the Rust markup.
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

for (const { path, name } of PAGES) {
  test(`${name} looks like the baseline`, { tag: '@visual' }, async ({ page }) => {
    await page.goto(path, { waitUntil: 'networkidle' });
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
}
