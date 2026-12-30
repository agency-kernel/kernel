// G-RESP-2: a wide records list fits its frame. Columns with a `priority` give way, the highest number first, while
// the table is wider than its frame, and come back when the frame grows. A note names the hidden columns. The
// row-actions column stays pinned at the end. A `collapse: cards` list with `collapse_at: medium` shows cards on a
// tablet too. Checked at 375, 768 and 1440 px: no sideways scroll on the page or inside the list's frame. The learners
// page is compiled here with twelve columns; the records API is mocked.
// @ts-expect-error pngjs ships no types
import { PNG } from 'pngjs';
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { horizontalOverflow, WEB } from './util';
import { sizeClassFor } from '@s4/runtime';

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

// Opens the page, then waits for the document of this width's size class: after a resize the previous width's document
// stays on screen until the new one arrives, and a check made on it measures the wrong layout (kds #448, review)
async function open(page: Page) {
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const size = sizeClassFor(page.viewportSize()!.width);
  await expect(page.locator('.app'), `THE ${size.toUpperCase()} DOCUMENT IS ON SCREEN`).toHaveAttribute('data-size', size);
}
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

// G-PCC-PW14 (K-RESP): the header rule and the row lines run on under the pinned actions cell. A sticky cell in a
// collapsed-border table paints its background over the table's borders, so the lines stopped where it starts. Read
// from the pixels drawn: the line's colour under a plain cell and under the pinned one.
for (const wide of [false, true])
test(`G-PCC-PW14 web: the header rule and the row lines run on under the pinned actions cell${wide ? ' (a list wider than its frame)' : ''}`, async ({ page }) => {
  for (const width of [1440, 768, 375]) {
    await page.setViewportSize({ width, height: 900 });
    await setUp(page, wide ? { columns: COLUMNS.map(({ priority, ...c }: any) => c) } : {});
    await open(page);
    const rows = list(page).locator('tbody tr');
    // wait for the layout this width ends on, never ask once: at 375 the table can show a moment before the list turns
    // into cards, and a header seen then is gone when it is measured (kds #448)
    if (width === 375) {
      await expect(list(page).locator('li.card').first()).toBeVisible();
      await expect(rows).toHaveCount(0);
      continue;
    }
    await expect(list(page).locator('thead th.col-actions'), `G-PCC-PW14: A TABLE AT ${width} PX`).toBeVisible();
    const png = PNG.sync.read(await page.screenshot());
    const at = (x: number, y: number) => {
      const i = (Math.round(y) * png.width + Math.round(x)) * 4;
      return [png.data[i], png.data[i + 1], png.data[i + 2]].join(',');
    };
    for (const [name, plain, pinned] of [
      ['header rule', list(page).locator('thead th').first(), list(page).locator('thead th.col-actions')],
      ['row line', rows.first().locator('td').first(), rows.first().locator('td.col-actions')],
    ] as const) {
      const a = (await plain.boundingBox())!;
      const b = (await pinned.boundingBox())!;
      const y = a.y + a.height - 0.5;
      expect(at(b.x + b.width / 2, y), `G-PCC-PW14: THE ${name.toUpperCase()} RUNS ON UNDER THE PINNED CELL (${width} px)`).toBe(at(a.x + a.width / 2, y));
    }
  }
});

// G-PCC-PW14 (pcc, orchestrator #91): the table's frame runs on above, beside and below the pinned actions cell. The
// frame was an inset shadow of the scrolling box, painted under its cells, so the pinned cell's opaque surface hid its
// top edge (x 1548 to 1647 at about 1650 px). Read from the pixels: the frame's top line above "Actions" and above a
// plain header cell, and its end edge beside the pinned cell.
test('G-PCC-PW14 web: the table frame runs on above and beside the pinned actions cell', async ({ page }) => {
  for (const width of [1650, 1440, 768]) {
    await page.setViewportSize({ width, height: 900 });
    await setUp(page, {});
    await open(page);
    await expect(list(page).locator('tbody tr').first()).toBeVisible();
    // a frame colour that shows against any surface: the check is what is drawn over what, not the theme's colour
    await page.addStyleTag({ content: '.tbl-wrap { --table-frame-border: rgb(200, 0, 0); }' });
    const frame = (await list(page).locator('.tbl-wrap').boundingBox())!;
    const plain = (await list(page).locator('thead th').first().boundingBox())!;
    const pinned = (await list(page).locator('thead th.col-actions').boundingBox())!;
    const png = PNG.sync.read(await page.screenshot());
    const at = (x: number, y: number) => {
      const i = (Math.floor(y) * png.width + Math.floor(x)) * 4;
      return [png.data[i], png.data[i + 1], png.data[i + 2]].join(',');
    };
    const top = frame.y + 0.5;
    expect(at(pinned.x + pinned.width / 2, top), `G-PCC-PW14: THE FRAME'S TOP RUNS ON ABOVE THE PINNED CELL (${width} px)`).toBe(at(plain.x + plain.width / 2, top));
    const end = frame.x + frame.width - 0.5;
    expect(at(end, pinned.y + pinned.height / 2), `G-PCC-PW14: THE FRAME'S END EDGE RUNS ON BESIDE THE PINNED CELL (${width} px)`).toBe(at(frame.x + 0.5, plain.y + plain.height / 2));
  }
});
