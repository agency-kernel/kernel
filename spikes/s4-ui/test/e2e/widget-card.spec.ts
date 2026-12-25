// G-UIK-4: a dashboard's widget card (icon title, overline, count, header icon actions, a short list of rows each
// opening its record, an empty state, a "see all" link) and a section header (the same header alone, unframed).
// Checked at 375, 768 and 1440 px: no sideways scroll. The learners page is compiled here with a section header and
// two cards above its list; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { horizontalOverflow, NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = Array.from({ length: 7 }, (_, i) => ({ id: `l${i + 1}`, last_name: `Martin-Delacroix-Beaumont ${i + 1}`, first_name: 'Ana', level: 'middle', mode: 'remote', status: 'active' }));

const HEAD = { type: 'block', id: 'learners_head', block: 'widget-card@1', props: { variant: 'section', title: 'Learners', overline: 'This term', icon: 'users', count: { query: 'q.learners.list' } } };
const LATEST = {
  type: 'block',
  id: 'latest',
  block: 'widget-card@1',
  props: {
    title: 'Latest learners',
    icon: 'user-plus',
    count: { query: 'q.learners.list' },
    list: { query: 'q.learners.list', title: 'last_name', meta: ['first_name', 'level'], max: 5, link: { route: 'page.learners', args: { id: 'row.id' } } },
    empty: 'No learner yet',
    more: { route: 'page.sessions', label: 'See all sessions' },
  },
};
const TODAY = {
  type: 'block',
  id: 'today',
  block: 'widget-card@1',
  props: { title: 'Reports to read', overline: 'Reporting', icon: 'file-text', list: { query: 'q.report_sections.list', title: 'status', meta: ['due_at'] }, empty: 'No report to read' },
  actions: [
    { route: 'page.reports', label: 'Open the reports', icon: 'file-text' },
    { route: 'page.cohorts', label: 'All cohorts', icon: 'arrow-right' },
    // pruned: a manager may not open the calendar
    { route: 'page.calendar', label: 'Open the calendar', icon: 'calendar' },
  ],
};

type Opts = { reports?: () => Promise<[number, unknown]>; base?: string; extra?: unknown[] };

async function setUp(page: Page, roles = 'manager', at = 'page.learners', o: Opts = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  const root = files.pages['page.learners'].layout;
  root.children.unshift(HEAD, LATEST, TODAY);
  files.pages['page.sessions'].layout.children.unshift(structuredClone(HEAD), ...(o.extra ?? []).map((n) => structuredClone(n)));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: roles.split(','), size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', async (route) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: ROWS.length, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: ROWS, total: ROWS.length, can: {} });
    if (kind === 'records' && entity === 'report_section' && !id && o.reports) {
      const [status, body] = await o.reports();
      return json(route, status, body);
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${o.base ?? WEB}/?tenant=${TENANT}&roles=${roles}&client=web-1&locale=en#/${at}`);
}

const card = (page: Page, id: string) => page.locator(`[data-node="${id}"]`);

for (const width of [375, 768, 1440])
  test(`G-UIK-4 web: at ${width} px the section header and the widget cards draw without sideways scroll`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await setUp(page);
    // the section header: a level-2 heading with its count, the overline above it, unframed (not a block card)
    const head = card(page, 'learners_head');
    await expect(head.getByRole('heading', { level: 2, name: /Learners/ }), 'WIDGET: SECTION HEADING').toBeVisible();
    await expect(head.locator('.widget-count'), 'WIDGET: SECTION COUNT').toHaveText('7');
    await expect(head.getByText('This term')).toBeVisible();
    expect(await head.evaluate((e) => e.classList.contains('block')), 'WIDGET: A SECTION IS UNFRAMED').toBe(false);
    // the list card: a region named by its title, at most `max` rows, each a link to its record, the "see all" link
    const latest = page.getByRole('region', { name: /Latest learners/ });
    await expect(latest, 'WIDGET: A CARD IS A NAMED REGION').toBeVisible();
    await expect(latest.getByRole('listitem'), 'WIDGET: AT MOST MAX ROWS').toHaveCount(5);
    const first = latest.getByRole('link', { name: /Martin-Delacroix-Beaumont 1/ });
    await expect(first).toHaveAttribute('href', /page\.learners\?id=l1/);
    await expect(first, 'WIDGET: META AFTER THE TITLE').toContainText('Ana · middle');
    await expect(latest.getByRole('link', { name: 'See all sessions' })).toHaveAttribute('href', /page\.sessions/);
    // the empty card: its empty line, and its header actions as icon buttons named by their labels
    const today = card(page, 'today');
    await expect(today.getByText('No report to read'), 'WIDGET: EMPTY STATE').toBeVisible();
    const cal = today.getByRole('link', { name: 'Open the reports' });
    await expect(cal, 'WIDGET: AN ICON ACTION IS NAMED BY ITS LABEL').toBeVisible();
    await expect(cal).toHaveText('');
    await expect(today.getByRole('link', { name: 'Open the calendar' }), 'WIDGET: AN ACTION THE READER MAY NOT USE IS DROPPED').toHaveCount(0);
    const box = (await cal.boundingBox())!;
    expect(box.width, 'WIDGET: AN ICON ACTION IS A FULL TARGET').toBeGreaterThanOrEqual(24);
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'WIDGET: NO SIDEWAYS SCROLL').toBeLessThanOrEqual(o.client);
    // nothing in a card spills out of it
    for (const id of ['learners_head', 'latest', 'today']) {
      const spill = await card(page, id).evaluate((el) => el.scrollWidth - el.clientWidth);
      expect(spill, `WIDGET: ${id} HOLDS ITS CONTENT`).toBeLessThanOrEqual(1);
    }
  });

test('G-UIK-4 web: the keyboard reaches each row link, the see-all link and the header actions in reading order', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  await setUp(page);
  const latest = page.getByRole('region', { name: /Latest learners/ });
  await expect(latest.getByRole('listitem')).toHaveCount(5);
  await latest.getByRole('link').first().focus();
  const names: string[] = [];
  for (let i = 0; i < 9; i++) {
    names.push(await page.evaluate(() => (document.activeElement as HTMLElement).getAttribute('aria-label') || (document.activeElement as HTMLElement).innerText.split('\n')[0]));
    await page.keyboard.press('Tab');
  }
  expect(names.slice(0, 5), 'WIDGET: ROWS IN ORDER').toEqual([1, 2, 3, 4, 5].map((n) => `Martin-Delacroix-Beaumont ${n}`));
  expect(names[5]).toBe('See all sessions');
  expect(names.slice(6, 8), 'WIDGET: HEADER ACTIONS BY KEYBOARD').toEqual(['Open the reports', 'All cohorts']);
  // Enter on a row opens its record
  await latest.getByRole('link').first().focus();
  await page.keyboard.press('Enter');
  await expect.poll(() => page.evaluate(() => location.hash)).toContain('id=l1');
});

test('G-UIK-4 web: a reader who may not run the count query keeps the header without the count', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page, 'tutor', 'page.sessions');
  const head = card(page, 'learners_head');
  await expect(head.getByRole('heading', { level: 2, name: /Learners/ })).toBeVisible();
  await expect(head.locator('.widget-count'), 'WIDGET: NO COUNT WITHOUT THE QUERY').toHaveCount(0);
});

// rev6 #59 MUST 1: a failed read is an error with a Retry, never the empty line; a read on its way is said (web and
// native).
for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`G-UIK-4 ${name}: a failed list read shows the error and a Retry, not the empty line`, async ({ page }) => {
    await page.setViewportSize({ width: 768, height: 900 });
    let n = 0;
    await setUp(page, 'manager', 'page.learners', { base, reports: async () => (n++ === 0 ? [503, { code: 'internal.error', params: {} }] : [200, { items: [], total: 0, can: {} }]) });
    const today = card(page, 'today').or(page.getByTestId('node-today'));
    const alert = page.getByRole('alert').filter({ has: page.getByRole('button', { name: 'Retry' }) });
    await expect(alert, `WIDGET ${name}: A FAILED READ IS AN ERROR`).toBeVisible();
    await expect(today.getByText('No report to read'), `WIDGET ${name}: NOT THE EMPTY LINE`).toHaveCount(0);
    await alert.getByRole('button', { name: 'Retry' }).click();
    await expect(page.getByText('No report to read'), `WIDGET ${name}: retry reads again`).toBeVisible();
  });

  test(`G-UIK-4 ${name}: a list read on its way shows the loading state, then the rows`, async ({ page }) => {
    await page.setViewportSize({ width: 768, height: 900 });
    let release!: () => void;
    const held = new Promise<void>((r) => (release = r));
    await setUp(page, 'manager', 'page.learners', { base, reports: async () => (await held, [200, { items: [], total: 0, can: {} }]) });
    await expect(page.getByText("Latest learners").first()).toBeVisible();
    await expect(page.getByRole('status').filter({ hasText: 'Loading' }).first(), `WIDGET ${name}: LOADING SHOWN`).toBeVisible();
    await expect(page.getByText('No report to read'), `WIDGET ${name}: NOT EMPTY WHILE LOADING`).toHaveCount(0);
    release();
    await expect(page.getByText('No report to read')).toBeVisible();
  });

  // rev6 #59 MUST 2: a row's values are drawn as the other record blocks draw them: a state by its label, a timestamp
  // in the reader's format, never the raw code or ISO text.
  test(`G-UIK-4 ${name}: row values are drawn by their labels and formats`, async ({ page }) => {
    await page.setViewportSize({ width: 768, height: 900 });
    await setUp(page, 'manager', 'page.learners', { base, reports: async () => [200, { items: [{ id: 'rs1', status: 'submitted', due_at: '2026-12-22T17:00:00Z' }], total: 1, can: {} }] });
    await expect(page.getByText('Handed in').first(), `WIDGET ${name}: A STATE BY ITS LABEL`).toBeVisible();
    await expect(page.getByText('submitted', { exact: true }), `WIDGET ${name}: NOT THE STATE CODE`).toHaveCount(0);
    await expect(page.getByText(/2026-12-22T17:00/), `WIDGET ${name}: NOT THE ISO TEXT`).toHaveCount(0);
    await expect(page.getByText(/2026|Dec/).first(), `WIDGET ${name}: THE DATE IN THE READER'S FORMAT`).toBeVisible();
  });
}

// rev6 #59 NIT 3: a list the reader may not read is pruned, and the card then draws no empty line (it may be untrue).
test('G-UIK-4 web: a card whose list the reader may not read draws no empty line', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page, 'tutor', 'page.sessions', { extra: [LATEST] });
  await expect(page.getByRole('region', { name: /Latest learners/ })).toBeVisible();
  await expect(page.getByText('No learner yet'), 'WIDGET: NO EMPTY LINE FOR A PRUNED LIST').toHaveCount(0);
});

// G-PCL-25 (rev8 #210): a header action with an icon, drawn by the card itself, holds its `show_if` too: a route and a
// command whose rule fails are not drawn; a route whose rule holds is. The rules read the page scope (`params`), so the
// compiler leaves them to the renderer; the page opens with `tab=a`.
const RULED = {
  type: 'block',
  id: 'ruled',
  block: 'widget-card@1',
  props: { title: 'Ruled actions', icon: 'users' },
  actions: [
    { route: 'page.learners', label: 'Hidden route', icon: 'arrow-right', show_if: "params.tab == 'never'" },
    { command: 'learner.create', label: 'Hidden command', icon: 'user-plus', show_if: "params.tab == 'never'" },
    { route: 'page.learners', label: 'Shown route', icon: 'users', show_if: "params.tab == 'a'" },
  ],
};
for (const width of [375, 1440])
  test(`G-PCL-25 web ${width}: AN ICON ACTION OF A CARD HOLDS ITS SHOW_IF`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await setUp(page, 'manager', 'page.sessions?tab=a', { extra: [RULED] });
    const c = card(page, 'ruled');
    await expect(c.getByRole('link', { name: 'Shown route' })).toBeVisible();
    await expect(c.getByRole('link', { name: 'Hidden route' }), 'G-PCL-25 web: AN ICON ROUTE WHOSE SHOW_IF FAILS IS NOT DRAWN').toHaveCount(0);
    await expect(c.getByRole('button', { name: 'Hidden command' }), 'G-PCL-25 web: AN ICON COMMAND WHOSE SHOW_IF FAILS IS NOT DRAWN').toHaveCount(0);
  });
