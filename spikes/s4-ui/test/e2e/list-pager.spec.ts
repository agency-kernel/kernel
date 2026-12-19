// G-PCC-PW5 in the browser: a records list with `pager: numbered` ends in a footer with "Showing x–y of n", Previous, the
// page numbers (first, last, around the current one, gaps between), Next and a "Go to" page entry, on web and native.
// The learners page with 5 rows a page over 60 mocked learners (12 pages); the records API answers by offset and limit.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = Array.from({ length: 60 }, (_, i) => ({ id: `l-${i + 1}`, last_name: `Learner ${String(i + 1).padStart(2, '0')}`, first_name: 'Sam', level: 'middle', mode: 'remote', status: 'active', _can: {} }));

async function open(page: Page, base: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  const visit = (n: any) => {
    if (n?.id === 'list') Object.assign(n.props, { page_size: 5, pager: 'numbered', collapse: undefined });
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(files.pages['page.learners'].layout);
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
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) {
      const offset = Number(u.searchParams.get('offset') ?? 0);
      const limit = Number(u.searchParams.get('limit') ?? 25);
      return json(route, 200, { items: ROWS.slice(offset, offset + limit), total: ROWS.length, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
}

test('G-PCC-PW5 web: the numbered pager shows the range, the pages with gaps, and goes to a page', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await open(page, WEB);
  const list = page.locator('[data-node="list"]');
  const footer = list.locator('.pager.numbered');
  await expect(footer.getByRole('status'), 'G-PCC-PW5 web: RANGE SHOWN').toHaveText('Showing 1–5 of 60');
  const pages = footer.getByRole('navigation', { name: 'Pages' });
  await expect(pages.locator('.page, .gap'), 'G-PCC-PW5 web: FIRST PAGES, A GAP, THE LAST').toHaveText(['1', '2', '…', '12']);
  await expect(pages.getByRole('button', { name: 'Page 1', exact: true })).toHaveAttribute('aria-current', 'page');
  await expect(pages.getByRole('button', { name: 'Previous' })).toBeDisabled();
  await pages.getByRole('button', { name: 'Page 2', exact: true }).click();
  await expect(footer.getByRole('status'), 'G-PCC-PW5 web: A PAGE BUTTON MOVES').toHaveText('Showing 6–10 of 60');
  await expect(list.getByText('Learner 06')).toBeVisible();
  await expect(pages.getByRole('button', { name: 'Page 2', exact: true })).toHaveAttribute('aria-current', 'page');
  const goTo = pages.getByRole('spinbutton', { name: 'Go to page' });
  await goTo.fill('7');
  await goTo.press('Enter');
  await expect(footer.getByRole('status'), 'G-PCC-PW5 web: GO TO MOVES').toHaveText('Showing 31–35 of 60');
  await expect(pages.locator('.page, .gap')).toHaveText(['1', '…', '6', '7', '8', '…', '12']);
  await expect(goTo, 'G-PCC-PW5 web: GO TO HELD TO THE PAGES').toHaveAttribute('max', '12');
  // A number typed and left without Enter does not move the list (as on native): Next goes on from page 7
  await goTo.fill('3');
  await goTo.blur();
  await pages.getByRole('button', { name: 'Next' }).click();
  await expect(footer.getByRole('status'), 'G-PCC-PW5 web: LEAVING THE BOX STAYS').toHaveText('Showing 36–40 of 60');
  await goTo.fill('99');
  await goTo.press('Enter');
  await expect(footer.getByRole('status'), 'G-PCC-PW5 web: PAST THE LAST GOES TO THE LAST').toHaveText('Showing 56–60 of 60');
  await expect(pages.getByRole('button', { name: 'Next' })).toBeDisabled();
  await expect(list.locator('p.meta[data-total]'), 'the simple range line is not drawn twice').toHaveCount(1);
});

test('G-PCC-PW5 native: the numbered pager shows the range and moves by page and by Go to', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await open(page, NATIVE);
  await expect(page.getByText('Showing 1–5 of 60'), 'G-PCC-PW5 native: RANGE SHOWN').toBeVisible();
  const pages = page.getByRole('navigation', { name: 'Pages' });
  await pages.getByRole('button', { name: '2', exact: true }).click();
  await expect(page.getByText('Showing 6–10 of 60'), 'G-PCC-PW5 native: A PAGE BUTTON MOVES').toBeVisible();
  const goTo = pages.getByRole('textbox', { name: 'Go to page' });
  await goTo.fill('12');
  await goTo.press('Enter');
  await expect(page.getByText('Showing 56–60 of 60'), 'G-PCC-PW5 native: GO TO MOVES').toBeVisible();
});
