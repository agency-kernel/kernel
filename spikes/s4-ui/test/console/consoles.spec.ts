import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const AGENCY_MENU = ['Home', 'Look & words', 'How we work', 'Messages', 'People & access', 'Connections'];
const PLATFORM_MENU = ['Home', 'Agencies', 'Versions', 'Limits & stops', 'Support & team'];

const menu = (page: Page) => page.getByRole('navigation', { name: 'Console' });
const hrefs = (page: Page) => page.locator('a[href]').evaluateAll((as) => as.map((a) => a.getAttribute('href') ?? ''));

test('agency console: its own six-item menu, the current item marked, no platform link anywhere', async ({ page }) => {
  await open(page, FIXTURES, `#/agency/${T1}/settings`, 1280, `?tenant=${T1}`);
  await expect(menu(page).getByRole('link')).toHaveText(AGENCY_MENU);
  await expect(menu(page).locator('[aria-current="page"]')).toHaveText('How we work');
  await expect(page.getByRole('heading', { name: 'Settings', level: 1 })).toBeVisible();
  for (const hash of ['home', 'theme', 'settings', 'messages', 'access', 'connections', 'publish']) {
    await page.evaluate((h) => (location.hash = h), `#/agency/${T1}/${hash}`);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    for (const h of await hrefs(page)) expect(h, hash).not.toMatch(/#\/platform/);
  }
});

for (const [locale, word] of [['en', /platform/i], ['fr', /plateforme/i]] as const)
  test(`agency console (${locale}): the menu and header never say ${word.source}`, async ({ page }) => {
    await open(page, LIVE, `#/agency/${T1}/home`, 1280, `?tenant=${T1}&locale=${locale}`);
    await expect(menu(page).getByRole('link')).toHaveCount(6);
    expect(await page.locator('header.brand').innerText()).not.toMatch(word);
    expect(await menu(page).innerText()).not.toMatch(word);
    // nor the home page an agency sees (its in-page wording is row bo-ux-plain-words)
    expect(await page.locator('main.content').innerText()).not.toMatch(word);
  });

test('agency console: never asks for the platform agency list', async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (r) => asked.push(r.url()));
  await open(page, FIXTURES, `#/agency/${T1}/home`, 1280, `?tenant=${T1}`);
  await expect(page.locator('[data-card="settings"]')).toContainText('settings set');
  await expect(page.locator('[data-card="home"]')).toHaveCount(0);
  expect(asked.filter((u) => u.includes('platform-tenants') || u.includes('/v1/platform/'))).toEqual([]);
  // the platform console does read it
  await page.evaluate((h) => (location.hash = h), '#/platform/agencies');
  await expect(page.getByRole('table')).toContainText('Example Tutoring North');
  expect(asked.some((u) => u.includes('platform-tenants'))).toBe(true);
});

test('platform console: its own menu; Agencies opens an agency', async ({ page }) => {
  await open(page, FIXTURES, '#/platform/agencies', 1280);
  await expect(menu(page).getByRole('link')).toHaveText(PLATFORM_MENU);
  await expect(menu(page).locator('[aria-current="page"]')).toHaveText('Agencies');
  await page.getByRole('table').getByRole('link', { name: 'Example Tutoring North' }).click();
  await expect(page).toHaveURL(new RegExp(`#/agency/${T1}/home$`));
  await expect(menu(page).getByRole('link')).toHaveText(AGENCY_MENU);
});

test('connections: not connected, naming no endpoint while none is built', async ({ page }) => {
  await open(page, LIVE, `#/agency/${T1}/connections`, 1280, `?tenant=${T1}`);
  await expect(page.locator('[data-state="not-connected"]')).toContainText('What it reads is not built yet.');
});
