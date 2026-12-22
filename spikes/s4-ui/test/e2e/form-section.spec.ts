// G-UIK-1: a create form in section cards (icon tile, overline, description) with two or three columns from a tablet
// and one on a phone, a field across its row (`span`), opened as an inline panel above the list (title, subtitle,
// close, accent rule) instead of the side drawer. Checked at 375, 768 and 1440 px: no sideways scroll. The learners
// page is compiled here with its creator region moved above the list; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { horizontalOverflow, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [{ id: 'l1', last_name: 'Martin', first_name: 'Ana', level: 'middle', mode: 'remote', status: 'active' }];
const SUBTITLE = 'Add a learner to this site';

async function setUp(page: Page, inline: boolean) {
  const files: any = structuredClone(loadTenant(TENANT));
  const root = files.pages['page.learners'].layout;
  const at = root.children.findIndex((n: any) => n.id === 'creator');
  const [creator] = root.children.splice(at, 1);
  if (inline) {
    Object.assign(creator.drawer, { presentation: 'inline', subtitle: SUBTITLE });
    root.children.splice(root.children.findIndex((n: any) => n.id === 'list'), 0, creator);
  } else root.children.push(creator);
  const form = creator.children[0];
  form.props.layout = [
    { group: 'Identity', variant: 'card', icon: 'user', description: 'Who the learner is', columns: { compact: 1, medium: 2, expanded: 3 }, fields: ['first_name', 'last_name', 'birth_date', 'email'] },
    { group: 'Schooling', variant: 'card', icon: 'book', columns: { compact: 1, medium: 2, expanded: 3 }, fields: ['level', 'mode', { field: 'notes', widget: 'textarea', span: 3 }] },
  ];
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

const open = (page: Page) => page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
const panel = (page: Page) => page.locator('[data-presentation="inline"]');
/** How many columns a group's grid draws: the distinct left edges of its fields' boxes. */
const columnsOf = (page: Page, group: string) =>
  page.getByRole('group', { name: group }).locator('.form-grid > .ff').evaluateAll((els) => new Set(els.map((e) => Math.round(e.getBoundingClientRect().left))).size);

for (const [width, cols] of [[1440, 3], [768, 2], [375, 1]] as const)
  test(`G-UIK-1 web: at ${width} px the create form is an inline panel above the list, its sections cards in ${cols} column${cols > 1 ? 's' : ''}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await setUp(page, true);
    await open(page);
    await expect(panel(page), 'G-UIK-1: AN INLINE PANEL').toBeVisible();
    await expect(page.getByRole('dialog'), 'G-UIK-1: NOT A DIALOG OVER THE PAGE').toHaveCount(0);
    await expect(panel(page).getByText(SUBTITLE)).toBeVisible();
    // the panel's title takes focus when it opens; the keyboard goes on into the form
    await expect(panel(page).getByRole('heading', { level: 2 }).first(), 'G-UIK-1: FOCUS ON THE PANEL').toBeFocused();
    const list = page.locator('[data-node="list"]');
    await expect(list.locator('tbody tr, li.card').first()).toBeVisible();
    const p = (await panel(page).boundingBox())!;
    const l = (await list.boundingBox())!;
    expect(p.y + p.height, 'G-UIK-1: THE PANEL ABOVE THE LIST').toBeLessThanOrEqual(l.y + 1);
    // section cards: a group named for a screen reader, its description read with it
    const identity = page.getByRole('group', { name: 'Identity' });
    await expect(identity, 'G-UIK-1: SECTION CARDS').toHaveAttribute('data-variant', 'card');
    await expect(identity).toHaveAccessibleDescription('Who the learner is');
    await expect(identity.locator('.form-section-icon svg')).toHaveCount(1);
    expect(await columnsOf(page, 'Identity'), 'G-UIK-1: COLUMNS BY WIDTH').toBe(cols);
    // notes across the whole row
    const grid = (await page.getByRole('group', { name: 'Schooling' }).locator('.form-grid').boundingBox())!;
    const notes = (await page.getByRole('group', { name: 'Schooling' }).locator('.form-grid > .ff').last().boundingBox())!;
    expect(notes.width, 'G-UIK-1: A FIELD ACROSS ITS ROW').toBeGreaterThan(grid.width - 2);
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'G-UIK-1: NO SIDEWAYS SCROLL').toBe(o.client);
  });

test('G-UIK-1 web: the inline panel closes by its link and opens again by the route', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page, true);
  await open(page);
  await panel(page).getByRole('link', { name: 'Close' }).click();
  await expect(panel(page)).toHaveCount(0);
  await expect(page.locator('[data-node="list"] tbody tr')).toHaveCount(1);
  await open(page);
  await expect(panel(page)).toBeVisible();
});

test('G-UIK-1 web: without presentation the create form stays the side drawer', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page, false);
  await open(page);
  await expect(page.getByRole('dialog')).toBeVisible();
  await expect(panel(page)).toHaveCount(0);
  await expect(page.getByRole('group', { name: 'Identity' })).toHaveAttribute('data-variant', 'card');
});
