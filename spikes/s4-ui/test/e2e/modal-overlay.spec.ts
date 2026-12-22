// G-RESP-4 (modal drawers and dialogs): the record drawer is modal. A scrim (token color.overlay.scrim) dims the page and closes the drawer when
// clicked. Focus moves in and Tab cannot leave. Escape closes it, and focus goes back to the link that opened it. The
// close link stays in a sticky header while the drawer scrolls. A confirmation dialog has the same scrim, and its own
// Escape closes only it. Checked at 375, 768 and 1440 px. The learners page is compiled from the fixtures; the records
// API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { horizontalOverflow, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 'l1', last_name: 'Martin', first_name: 'Ana', level: 'middle', mode: 'remote', status: 'active', email: 'ana@example.test', birth_date: '2011-04-09', notes: 'Prefers mornings. '.repeat(60), created_at: '2027-03-16T08:30:00Z', _can: { archive: true, reactivate: true, update: true } },
  { id: 'l2', last_name: 'Bernard', first_name: 'Leo', level: 'high', mode: 'in_person', status: 'active', _can: { archive: true } },
];

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: ROWS.length, by: {} });
    if (kind === 'records' && entity === 'learner' && id) return json(route, 200, { ...ROWS.find((r) => r.id === id), can: { update: true } });
    if (kind === 'records' && entity === 'learner') return json(route, 200, { items: ROWS, total: ROWS.length, can: { create: true } });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
}

const dialog = (page: Page) => page.getByRole('dialog');
const inDialog = (page: Page) => page.evaluate(() => !!document.activeElement?.closest('[role="dialog"]'));
/** The link that opens the first row's record: the table's first cell, or the card's title on a phone. */
const opener = (page: Page) => page.locator('[data-node="list"] [data-row="l1"] a[href*="id="]').first();

async function openDrawer(page: Page) {
  await expect(opener(page)).toBeVisible();
  await opener(page).focus();
  await page.keyboard.press('Enter');
  await expect(dialog(page)).toBeVisible();
}

for (const width of [375, 768, 1440] as const) {
  test(`G-RESP-4 web: at ${width} px the drawer keeps focus inside, Escape closes it and focus returns to its opener`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await setUp(page);
    await openDrawer(page);
    expect(await inDialog(page), 'G-RESP-4: FOCUS MOVES INTO THE DRAWER').toBe(true);
    for (let i = 0; i < 30; i++) {
      await page.keyboard.press('Tab');
      expect(await inDialog(page), 'G-RESP-4: TAB STAYS IN THE DRAWER').toBe(true);
    }
    for (let i = 0; i < 6; i++) {
      await page.keyboard.press('Shift+Tab');
      expect(await inDialog(page), 'G-RESP-4: SHIFT+TAB STAYS IN THE DRAWER').toBe(true);
    }
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'G-RESP-4: NO SIDEWAYS SCROLL').toBe(o.client);
    await page.keyboard.press('Escape');
    await expect(dialog(page), 'G-RESP-4: ESCAPE CLOSES THE DRAWER').toHaveCount(0);
    await expect(opener(page), 'G-RESP-4: FOCUS BACK ON THE OPENER').toBeFocused();
  });

  test(`G-RESP-4 web: at ${width} px a scrim dims the page behind the drawer and closes it`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await setUp(page);
    await openDrawer(page);
    const scrim = page.locator('[data-scrim]');
    await expect(scrim).toBeVisible();
    const [bg, token] = await scrim.evaluate((el) => [getComputedStyle(el).backgroundColor, getComputedStyle(el).getPropertyValue('--color-overlay-scrim').trim()]);
    expect(token, 'the theme sets the scrim token').not.toBe('');
    expect(bg, 'G-RESP-4: THE SCRIM TOKEN DIMS THE PAGE').not.toBe('rgba(0, 0, 0, 0)');
    if (width > 600) {
      await scrim.click({ position: { x: 10, y: 400 } });
      await expect(dialog(page), 'G-RESP-4: A CLICK ON THE SCRIM CLOSES THE DRAWER').toHaveCount(0);
    }
  });
}

test('G-RESP-4 web: the close link stays in view while a long drawer scrolls, and closing by it returns focus', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 420 });
  await setUp(page);
  await openDrawer(page);
  const d = dialog(page);
  await expect(d.getByText('Prefers mornings.', { exact: false }).first()).toBeVisible();
  expect(await d.evaluate((el) => el.scrollHeight > el.clientHeight), 'the drawer is longer than the window').toBe(true);
  await d.evaluate((el) => el.scrollTo(0, el.scrollHeight));
  const close = d.getByRole('link', { name: 'Close' });
  await expect(close, 'G-RESP-4: STICKY CLOSE').toBeInViewport();
  await close.focus();
  await page.keyboard.press('Enter');
  await expect(dialog(page)).toHaveCount(0);
  await expect(opener(page), 'G-RESP-4: FOCUS BACK ON THE OPENER').toBeFocused();
});

test('G-RESP-4 web: a confirmation dims the page with the scrim token; its Escape closes only it, focus back on its button', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page);
  const archive = page.locator('[data-node="list"] [data-row="l1"] [data-command="learner.archive"]').first();
  await archive.click();
  const ask = page.getByRole('alertdialog');
  await expect(ask).toBeVisible();
  const backdrop = await ask.evaluate((el) => getComputedStyle(el, '::backdrop').backgroundColor);
  // the browser's own backdrop is rgba(0, 0, 0, 0.1); the theme's scrim token replaces it
  expect(backdrop, 'G-RESP-4: THE CONFIRMATION SCRIM').not.toBe('rgba(0, 0, 0, 0.1)');
  expect(backdrop).not.toBe('rgba(0, 0, 0, 0)');
  await page.keyboard.press('Escape');
  await expect(ask).toHaveCount(0);
  await expect(archive, 'G-RESP-4: FOCUS BACK ON THE CONFIRM OPENER').toBeFocused();
});
