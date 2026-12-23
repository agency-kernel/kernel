// G-RESP-2: a wide records list fits its frame. Columns with a `priority` give way, the highest number first, while
// the table is wider than its frame, and come back when the frame grows. A note names the hidden columns. The
// row-actions column stays pinned at the end. A `collapse: cards` list with `collapse_at: medium` shows cards on a
// tablet too. Checked at 375, 768 and 1440 px: no sideways scroll on the page or inside the list's frame. The learners
// page is compiled here with twelve columns; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { horizontalOverflow, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [1, 2, 3].map((n) => ({
  id: `l${n}`, last_name: `Delacroix${n}`, first_name: 'Anastasia', full_name: `Anastasia Delacroix${n}`, level: 'middle', mode: 'in_person', status: 'active',
  email: `anastasia.delacroix${n}@example.test`, birth_date: '2011-04-09', created_at: '2027-03-16T08:30:00Z',
  site_label: 'NorthfieldCommunityCentre', group_label: 'WednesdayAfternoonGroup', notes: 'Prefers sessions after school',
  _can: { archive: true, reactivate: true },
}));
// most important first; a column without a priority never hides
export const COLUMNS = [
  { field: 'last_name', sort: true }, { field: 'first_name' }, { field: 'full_name', priority: 4 }, { field: 'level' },
  { field: 'mode', priority: 6 }, { field: 'email', priority: 3 }, { field: 'birth_date', format: 'date', priority: 7 },
  { field: 'site_label', priority: 5 }, { field: 'group_label', priority: 5 }, { field: 'notes', priority: 9 },
  { field: 'status' }, { field: 'created_at', format: 'date', priority: 8 },
];

async function setUp(page: Page, props: Record<string, unknown>) {
  const files: any = structuredClone(loadTenant(TENANT));
  const list = (n: any): any => (Array.isArray(n) ? n.map(list).find(Boolean) : n && typeof n === 'object' ? (n.id === 'list' ? n : Object.values(n).map(list).find(Boolean)) : undefined);
  const table = list(files.pages['page.learners']);
  delete table.props.card;
  Object.assign(table.props, { columns: COLUMNS, row_actions_inline: 2 }, props);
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
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: ROWS, total: ROWS.length, can: { create: true } });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
}

const open = (page: Page) => page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
const list = (page: Page) => page.locator('[data-node="list"]');

/** The list's frame does not scroll sideways, the page does not either, and the actions column ends inside the frame. */
async function fits(page: Page) {
  const o = await horizontalOverflow(page);
  expect(o.scroll, 'G-RESP-2: NO SIDEWAYS SCROLL').toBe(o.client);
  const frame = list(page).locator('.tbl-wrap');
  const f = await frame.evaluate((el) => ({ scroll: el.scrollWidth, client: el.clientWidth, right: el.getBoundingClientRect().right }));
  expect(f.scroll, 'G-RESP-2: THE TABLE FITS ITS FRAME').toBeLessThanOrEqual(f.client + 1);
  const actions = list(page).getByRole('columnheader', { name: 'Actions' });
  await expect(actions, 'G-RESP-2: ROW ACTIONS IN VIEW').toBeInViewport();
  const a = await actions.boundingBox();
  expect(a!.x + a!.width, 'G-RESP-2: ROW ACTIONS AT THE END OF THE FRAME').toBeLessThanOrEqual(f.right + 1);
}
const shownColumns = (page: Page) => list(page).locator('thead th').allInnerTexts();

for (const width of [1440, 768] as const)
  test(`G-RESP-2 web: at ${width} px a twelve-column list hides its least important columns and fits its frame`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await setUp(page, {});
    await open(page);
    await expect(list(page).locator('tbody tr')).toHaveCount(3);
    await fits(page);
    // the note lists the hidden columns in the order they gave way
    const note = list(page).locator('[data-hidden-columns]');
    const hidden = (await note.getAttribute('data-hidden-columns'))!.split(',');
    // highest number first: notes (9), created_at (8), birth_date (7), ... and never a column without a priority
    expect(hidden[0], 'G-RESP-2: THE LEAST IMPORTANT COLUMN HIDES FIRST').toBe('notes');
    for (const f of ['last_name', 'first_name', 'level', 'status']) expect(hidden).not.toContain(f);
    const order = ['notes', 'created_at', 'birth_date', 'mode', 'group_label', 'site_label', 'full_name', 'email'];
    expect(hidden, 'G-RESP-2: COLUMNS HIDE IN PRIORITY ORDER').toEqual(order.slice(0, hidden.length));
    // a screen reader hears which columns are hidden; they are gone from the table, its header row included
    await expect(note).toContainText('Hidden at this width:');
    expect((await shownColumns(page)).length).toBe(COLUMNS.length - hidden.length + 1);
    // the keyboard reaches the first row's actions
    const first = list(page).locator('tbody tr').first().locator('.col-actions [data-command]').first();
    await first.focus();
    await expect(first).toBeFocused();
  });

test('G-RESP-2 web: columns come back when the window grows', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  await setUp(page, {});
  await open(page);
  await expect(list(page).locator('tbody tr')).toHaveCount(3);
  const narrow = (await shownColumns(page)).length;
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect.poll(async () => (await shownColumns(page)).length, { message: 'G-RESP-2: HIDDEN COLUMNS COME BACK' }).toBeGreaterThan(narrow);
  await fits(page);
});

test('G-RESP-2 web: at 375 px a collapse: cards list shows cards, the page never scrolls sideways', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  await setUp(page, { collapse: 'cards' });
  await open(page);
  await expect(list(page).locator('li.card')).toHaveCount(3);
  const o = await horizontalOverflow(page);
  expect(o.scroll, 'G-RESP-2: NO SIDEWAYS SCROLL').toBe(o.client);
});

test('G-RESP-2 web: collapse_at: medium shows cards on a tablet and a fitting table on a wide screen', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  await setUp(page, { collapse: 'cards', collapse_at: 'medium' });
  await open(page);
  await expect(list(page).locator('li.card'), 'G-RESP-2: CARDS ON A TABLET').toHaveCount(3);
  expect((await horizontalOverflow(page)).scroll).toBe((await horizontalOverflow(page)).client);
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(list(page).locator('tbody tr'), 'G-RESP-2: A TABLE ON A WIDE SCREEN').toHaveCount(3);
  await fits(page);
});

test('G-RESP-2 web: without collapse_at a collapse: cards list stays a table on a tablet', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  await setUp(page, { collapse: 'cards' });
  await open(page);
  await expect(list(page).locator('tbody tr')).toHaveCount(3);
  await expect(list(page).locator('li.card')).toHaveCount(0);
});

test('G-RESP-2 web: a wide list without priorities still scrolls inside its frame, its row actions pinned in view', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  await setUp(page, { columns: COLUMNS.map(({ priority, ...c }: any) => c) });
  await open(page);
  await expect(list(page).locator('tbody tr')).toHaveCount(3);
  const o = await horizontalOverflow(page);
  expect(o.scroll, 'G-RESP-2: NO SIDEWAYS SCROLL').toBe(o.client);
  const frame = list(page).locator('.tbl-wrap');
  const f = await frame.evaluate((el) => ({ scroll: el.scrollWidth, client: el.clientWidth, right: el.getBoundingClientRect().right }));
  expect(f.scroll, 'the list is wider than its frame').toBeGreaterThan(f.client);
  await expect(list(page).locator('[data-hidden-columns]'), 'no priority, nothing hides').toHaveCount(0);
  const actions = list(page).getByRole('columnheader', { name: 'Actions' });
  await expect(actions, 'G-RESP-2: ROW ACTIONS PINNED IN VIEW').toBeInViewport({ ratio: 0.9 });
  const a = await actions.boundingBox();
  expect(a!.x + a!.width, 'G-RESP-2: ROW ACTIONS PINNED AT THE END OF THE FRAME').toBeLessThanOrEqual(f.right + 1);
  await expect(list(page).locator('tbody tr').first().locator('.col-actions [data-command]').first()).toBeInViewport();
});

test('G-PCC-PW14 web: the pinned actions column takes the surface of the block it sits on, header and rows', async ({ page }) => {
  for (const width of [1440, 768]) {
    await page.setViewportSize({ width, height: 900 });
    await setUp(page, {});
    await open(page);
    await expect(list(page).locator('tbody tr')).toHaveCount(3);
    const seen = await list(page).evaluate((el) => {
      // the colour a cell shows: its own background, else the first ancestor's that is not transparent
      const shown = (e: Element | null): string => {
        for (let x = e; x; x = x.parentElement) {
          const c = getComputedStyle(x).backgroundColor;
          if (c !== 'rgba(0, 0, 0, 0)' && c !== 'transparent') return c;
        }
        return '';
      };
      const first = (sel: string) => el.querySelector(sel);
      return {
        header: shown(first('thead th')),
        headerPinned: shown(first('thead th.col-actions')),
        row: shown(first('tbody td')),
        rowPinned: shown(first('tbody td.col-actions')),
      };
    });
    expect(seen.headerPinned, `G-PCC-PW14: THE PINNED HEADER CELL MATCHES THE HEADER (${width} px)`).toBe(seen.header);
    expect(seen.rowPinned, `G-PCC-PW14: THE PINNED CELL MATCHES ITS ROW (${width} px)`).toBe(seen.row);
  }
});
