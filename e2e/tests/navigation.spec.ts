import { clickNav, expect, navLink, test } from './fixtures.js';

// Navigation and page contents. Port of the original site's end-to-end suite (git history at 29c0a25) plus the active
// nav state and the mobile menu (design.md §6, §10, docs/rewrite/facts.md "Pages").

const NAV = [
  { label: 'ABOUT ME', path: '/', title: 'About me' },
  { label: 'RESUMÉ', path: '/resume', title: 'Resumé' },
  { label: 'CONTACT', path: '/contact', title: 'Contact me' },
  { label: 'MY SETUP', path: '/my-setup', title: 'My setup' },
  { label: 'TALKS', path: '/talks', title: 'Talks' },
] as const;

test('homepage: RESUMÉ click and back, homepage texts', async ({ page }) => {
  await page.goto('/');
  await clickNav(page, 'RESUMÉ');
  await expect(page).toHaveURL(/\/resume$/);
  await page.goBack();
  await expect(page).toHaveURL(/\/$/);

  const body = page.locator('body');
  await expect(page).toHaveTitle('About me | Tomas Kozak');
  await expect(body).toContainText('Computers Are My Thing');
  await expect(body).toContainText('Tomáš Kozák');
  await expect(body).toContainText('programmer');
  await expect(body).toContainText('09645870');
});

test('resume: texts', async ({ page }) => {
  await page.goto('/');
  await clickNav(page, 'RESUMÉ');
  await expect(page).toHaveURL(/\/resume$/);

  const body = page.locator('body');
  for (const text of ['PHP', 'Seznam.cz', 'ShipMonk', 'fulfillment', 'Showmax']) {
    await expect(body).toContainText(text);
  }
  await expect(body).toContainText('Professional Experience');
  await expect(body).toContainText('Academic Background');
});

test('resume: a skill row expands and collapses', async ({ page }) => {
  await page.goto('/resume');
  const toggle = page.locator('a[data-toggle="collapse"]').first();
  const panelId = ((await toggle.getAttribute('href')) ?? '').slice(1);
  const panel = page.locator(`[id="${panelId}"]`);

  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await toggle.click();
  await expect(panel).toHaveClass(/\bin\b/);
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await toggle.click();
  await expect(panel).not.toHaveClass(/\bin\b/);
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
});

test('my setup: navigation', async ({ page }) => {
  await page.goto('/');
  await clickNav(page, 'MY SETUP');
  await expect(page).toHaveURL(/\/my-setup$/);
  await expect(page.locator('h5.tittle', { hasText: 'My setup' })).toBeVisible();
});

test('talks: texts', async ({ page }) => {
  await page.goto('/');
  await clickNav(page, 'TALKS');
  await expect(page).toHaveURL(/\/talks$/);

  const body = page.locator('body');
  for (const text of [
    'TALKS',
    'MONITORING INTRODUCTION',
    'Source code',
    'Slides',
    'Online stream',
    'LIFE WITH PACKAGE MANAGER',
    'MONITORING INTRODUCTION 2',
  ]) {
    await expect(body).toContainText(text);
  }
});

test('contact: navigation', async ({ page }) => {
  await page.goto('/');
  await clickNav(page, 'CONTACT');
  await expect(page).toHaveURL(/\/contact$/);
  await expect(page.locator('#contact_form_main')).toBeVisible();
});

test('sitemap.xml is served', async ({ request }) => {
  const response = await request.get('/sitemap.xml');
  expect(response.status()).toBe(200);
});

for (const item of NAV) {
  test(`nav link ${item.label} marks itself active`, async ({ page }) => {
    await page.goto(item.path);
    await expect(page).toHaveTitle(`${item.title} | Tomas Kozak`);

    const active = page.locator('#nav-tabis li.active');
    await expect(active).toHaveCount(1);
    await expect(active.locator('a')).toHaveAttribute('href', item.path);
    await expect(active).toContainText(item.label);
  });
}

test.describe('mobile menu', () => {
  test.beforeEach(({ isMobile }) => {
    test.skip(!isMobile, 'the MENU button exists only on narrow viewports');
  });

  test('MENU opens the navigation and a link navigates', async ({ page }) => {
    await page.goto('/');
    const toggle = page.locator('button.navbar-toggle');
    const nav = page.locator('#nav-tabis');
    const talks = navLink(page, 'TALKS');

    await expect(toggle).toBeVisible();
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await expect(talks).toBeHidden();

    await toggle.click();
    await expect(nav).toHaveClass(/\bin\b/);
    await expect(toggle).toHaveAttribute('aria-expanded', 'true');
    await expect(toggle).not.toHaveClass(/\bcollapsed\b/);
    await expect(talks).toBeVisible();

    await talks.click();
    await expect(page).toHaveURL(/\/talks$/);
    await expect(page).toHaveTitle('Talks | Tomas Kozak');
  });

  test('MENU closes the navigation again', async ({ page }) => {
    await page.goto('/');
    const toggle = page.locator('button.navbar-toggle');
    await toggle.click();
    await expect(page.locator('#nav-tabis')).toHaveClass(/\bin\b/);
    await toggle.click();
    await expect(page.locator('#nav-tabis')).not.toHaveClass(/\bin\b/);
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  });
});
