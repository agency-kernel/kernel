import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const T2 = '00000000-0000-4000-8000-00000000a002';
const AGENCY_MENU = ['Home', 'Look & words', 'Forms', 'How we work', 'Messages', 'People & access', 'Connections'];
const PLATFORM_MENU = ['Home', 'Agencies', 'Versions', 'Limits & stops', 'Support & team'];

const menu = (page: Page) => page.getByRole('navigation', { name: 'Console' });
const hrefs = (page: Page) => page.locator('a[href]').evaluateAll((as) => as.map((a) => a.getAttribute('href') ?? ''));

test('agency console: its own seven-item menu, the current item marked, no platform link anywhere', async ({ page }) => {
  await open(page, FIXTURES, `#/agency/${T1}/settings`, 1280, `?tenant=${T1}`);
  await expect(menu(page).getByRole('link')).toHaveText(AGENCY_MENU);
  await expect(menu(page).locator('[aria-current="page"]')).toHaveText('How we work');
  await expect(page.getByRole('heading', { name: 'Settings', level: 1 })).toBeVisible();
  await expect(page.getByTestId('operator-banner')).toHaveCount(0);
  for (const hash of ['home', 'theme', 'settings', 'messages', 'access', 'connections', 'publish']) {
    await page.evaluate((h) => (location.hash = h), `#/agency/${T1}/${hash}`);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    for (const h of await hrefs(page)) expect(h, hash).not.toMatch(/#\/platform/);
  }
});

for (const [locale, word] of [['en', /platform/i], ['fr', /plateforme/i]] as const)
  test(`agency console (${locale}): the menu and header never say ${word.source}`, async ({ page }) => {
    await open(page, LIVE, `#/agency/${T1}/home`, 1280, `?tenant=${T1}&locale=${locale}`);
    await expect(menu(page).getByRole('link')).toHaveCount(7);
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
  // the same page opened by the platform team does read it, for the agency's name
  await page.evaluate((h) => (location.hash = h), `#/platform/agencies/${T1}/home`);
  await expect(page.locator('[data-card="home"]')).toContainText('Example Tutoring North');
  expect(asked.some((u) => u.includes('platform-tenants'))).toBe(true);
});

test('platform console: its own menu, and an agency opened from Agencies under a banner naming it', async ({ page }) => {
  await open(page, FIXTURES, '#/platform/agencies', 1280);
  await expect(menu(page).getByRole('link')).toHaveText(PLATFORM_MENU);
  await expect(menu(page).locator('[aria-current="page"]')).toHaveText('Agencies');
  await page.getByRole('table').getByRole('link', { name: 'Example Tutoring North' }).click();
  await expect(page).toHaveURL(new RegExp(`#/platform/agencies/${T1}/home$`));
  const banner = page.getByTestId('operator-banner');
  await expect(banner).toContainText('You are looking at Example Tutoring North as the platform team.');
  await expect(page.locator('header.brand')).toContainText('Example Tutoring North');
  // the agency's menu, kept under the platform team's address so the banner stays on every page
  await expect(menu(page).getByRole('link')).toHaveText(AGENCY_MENU);
  await menu(page).getByRole('link', { name: 'How we work' }).click();
  await expect(page).toHaveURL(new RegExp(`#/platform/agencies/${T1}/settings$`));
  await expect(banner).toBeVisible();
  await banner.getByRole('link', { name: 'Back to all agencies' }).click();
  await expect(page).toHaveURL(/#\/platform\/agencies$/);
  await expect(banner).toHaveCount(0);
});

test('a menu item with several pages shows them as tabs, the item marked on each', async ({ page }) => {
  await open(page, FIXTURES, `#/agency/${T1}/theme`, 1280, `?tenant=${T1}`);
  const tabs = page.getByRole('navigation', { name: 'Look & words' });
  await expect(tabs.getByRole('link')).toHaveText(['Theme & brand', 'Screens', 'Terminology', 'Help']);
  await expect(tabs.locator('[aria-current="page"]')).toHaveText('Theme & brand');
  await tabs.getByRole('link', { name: 'Terminology' }).click();
  await expect(page).toHaveURL(new RegExp(`#/agency/${T1}/terminology$`));
  await expect(page.getByRole('heading', { name: 'Terminology', level: 1 })).toBeVisible();
  await expect(menu(page).locator('[aria-current="page"]')).toHaveText('Look & words');
  await page.evaluate((h) => (location.hash = h), `#/agency/${T1}/modules`);
  await expect(page.getByRole('navigation', { name: 'How we work' }).getByRole('link')).toHaveText(['Settings', 'Modules & automations']);
  // one page alone: no tabs
  await page.evaluate((h) => (location.hash = h), `#/agency/${T1}/messages`);
  await expect(page.locator('nav.tabs')).toHaveCount(0);
});

test('connections: not connected, naming no endpoint while none is built', async ({ page }) => {
  await open(page, LIVE, `#/agency/${T1}/connections`, 1280, `?tenant=${T1}`);
  await expect(page.locator('[data-state="not-connected"]')).toContainText('What it reads is not built yet.');
});

test('old addresses redirect, in place, to the same page of the right console', async ({ page }) => {
  const cases: [string, string, string][] = [
    ['', '#/platform/tenants', '#/platform/agencies'],
    ['', '#/platform/overview', '#/platform/home'],
    ['', '#/platform/audit', '#/platform/support'],
    // the sign-in named the agency: its own console
    [`?tenant=${T1}`, `#/tenant/${T1}/settings`, `#/agency/${T1}/settings`],
    [`?tenant=${T1}`, `#/tenant/${T1}/overview`, `#/agency/${T1}/home`],
    [`?tenant=${T1}`, '#/', `#/agency/${T1}/home`],
    [`?tenant=${T1}`, `#/agency/${T1}`, `#/agency/${T1}/home`],
    // the sign-in named another agency: the platform team's view of this one, never "Your agency"
    [`?tenant=${T1}`, `#/tenant/${T2}/settings`, `#/platform/agencies/${T2}/settings`],
    // no agency in the sign-in: the platform team's view of it
    ['', `#/tenant/${T1}/screens`, `#/platform/agencies/${T1}/screens`],
    ['', '#/', '#/platform/home'],
    ['', '#/nowhere', '#/platform/home'],
  ];
  for (const [search, from, to] of cases) {
    await open(page, FIXTURES, from, 1280, search);
    await expect(page, `${search} ${from}`).toHaveURL(new RegExp(`${to.replace(/[/#]/g, '\\$&')}$`));
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  }
});

for (const agency of [T2, T1])
  test(`an old address followed from the platform team's view keeps it (${agency === T1 ? 'the sign-in\'s agency' : 'another agency'})`, async ({ page }) => {
    // the screen editor still links its changes as `#/tenant/<agency>/publish`
    await open(page, FIXTURES, `#/platform/agencies/${agency}/screens`, 1280, `?tenant=${T1}`);
    const name = agency === T1 ? 'Example Tutoring North' : 'Example Tutoring South';
    await expect(page.getByTestId('operator-banner')).toContainText(name);
    const changes = page.getByTestId('draft-count');
    await expect(changes).toHaveAttribute('href', `#/tenant/${agency}/publish`);
    await changes.click();
    await expect(page).toHaveURL(new RegExp(`#/platform/agencies/${agency}/publish$`));
    await expect(page.getByTestId('operator-banner')).toContainText(name);
    await expect(page.locator('header.brand .name')).toHaveText(name);
  });
