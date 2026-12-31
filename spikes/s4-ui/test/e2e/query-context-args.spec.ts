// k-query-context-args (G108, what was left), in the browser. oakridge gets a shell mode switch (online: the sessions
// page, in person: the calendar) and its learners list reads `audience_mode: context.mode` in its args. Chosen in the
// switch, a mode is what the list asks for on a page of no mode, and the server's rows for that mode are all it
// shows; the other mode chosen, the list asks again for that one. Web at 375, 768 and 1440 px, native at 375 px; no
// page wider than the screen.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 'l1', first_name: 'Ana', last_name: 'Martin', level: 'middle', mode: 'online', status: 'active', created_at: '2026-09-01' },
  { id: 'l2', first_name: 'Ben', last_name: 'Durand', level: 'middle', mode: 'in_person', status: 'active', created_at: '2026-09-02' },
];
const SWITCH = {
  label: 'Mode',
  options: [
    { id: 'online', label: 'Online', route: 'page.sessions' },
    { id: 'in_person', label: 'In person', route: 'page.calendar' },
  ],
};

async function setUp(page: Page, base: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.navigation.mode_switch = SWITCH;
  files.navigation.items.push({ id: 'help', label: 'Help', icon: 'help', kind: 'help', href: 'https://help.example.test' });
  const list = files.pages['page.learners'].layout.children.find((n: any) => n.id === 'list');
  // as the server takes it: `audience_mode` with `audience=me` (records.rs refuses one without the other)
  list.props.args = { ...(list.props.args ?? {}), audience: "'me'", audience_mode: 'context.mode' };
  // a page data entry (read with the page, by the page's data key) reads it too
  const kpis = files.pages['page.learners'].data.kpis;
  kpis.args = { ...(kpis.args ?? {}), audience: "'me'", audience_mode: 'context.mode' };
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const asked: URL[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    asked.push(u);
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'screens') return json(route, 200, { version: 1, nodes: [], labels: {}, menu: { hidden: [], order: [] } });
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'help') return json(route, 200, { link: '', phone: u.searchParams.get('mode') === 'online' ? '+33 5 55 55 55 55' : '+33 1 23 45 67 89', texts: {} });
    if (kind === 'views') return json(route, 200, { items: [] });
    // the server refuses a mode asked without audience=me (field.wrong_type)
    if (kind === 'records' && u.searchParams.has('audience_mode') && u.searchParams.get('audience') !== 'me') return json(route, 400, { code: 'field.wrong_type', params: { field: 'audience_mode' } });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    // the server narrows the list to the mode asked, as `audience_mode` does
    if (kind === 'records' && entity === 'learner' && !id) {
      const mode = u.searchParams.get('audience_mode');
      const items = ROWS.filter((r) => !mode || r.mode === mode);
      return json(route, 200, { items, total: items.length, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.sessions`);
  return asked;
}

const modesAsked = (asked: URL[]) => asked.filter((u) => u.pathname === '/v1/records/learner').map((u) => u.searchParams.get('audience_mode'));
const countModes = (asked: URL[]) => asked.filter((u) => u.pathname === '/v1/records/learner/count').map((u) => u.searchParams.get('audience_mode'));
const noOverflow = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
const learners = (page: Page) => page.evaluate(() => (location.hash = '#/page.learners'));
// the switch has marked the mode on its own page (as the reader sees it) before the reader goes on
const marked = (page: Page, mode: string) => expect.poll(() => page.evaluate(() => sessionStorage.getItem('s4.mode.shell-mode-switch')), { message: `the switch marks ${mode}` }).toBe(mode);

async function run(page: Page, base: string, name: string) {
  const asked = await setUp(page, base);
  const modes = page.getByRole('navigation', { name: 'Mode' });
  await expect(modes, 'the shell offers the modes').toBeVisible();
  await marked(page, 'online');
  // the sessions page is the online mode's own page; the learners page names no mode: it reads the one chosen
  await learners(page);
  await expect(page.getByText('Martin').first(), `CONTEXT ${name}: THE CHOSEN MODE'S ROWS SHOW`).toBeVisible();
  await expect(page.getByText('Durand'), `CONTEXT ${name}: ONLY THE CHOSEN MODE'S ROWS`).toHaveCount(0);
  expect(modesAsked(asked).at(-1), `CONTEXT ${name}: THE LIST ASKS THE CHOSEN MODE`).toBe('online');
  await expect.poll(() => countModes(asked).at(-1), { message: `CONTEXT ${name}: THE PAGE DATA ASKS THE CHOSEN MODE` }).toBe('online');
  await modes.getByRole('link', { name: 'In person' }).click();
  await expect(page).toHaveURL(/page\.calendar/);
  await marked(page, 'in_person');
  await learners(page);
  await expect(page.getByText('Durand').first(), `CONTEXT ${name}: THE OTHER MODE'S ROWS SHOW`).toBeVisible();
  await expect(page.getByText('Martin'), `CONTEXT ${name}: NO ROW OF THE MODE LEFT`).toHaveCount(0);
  expect(modesAsked(asked).at(-1), `CONTEXT ${name}: THE LIST ASKS THE OTHER MODE`).toBe('in_person');
  await expect.poll(() => countModes(asked).at(-1), { message: `CONTEXT ${name}: THE PAGE DATA ASKS THE OTHER MODE` }).toBe('in_person');
  expect(await noOverflow(page)).toBe(true);
}

for (const width of [375, 768, 1440] as const)
  test(`k-query-context-args web at ${width} px: a list reads the mode chosen in the shell`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await run(page, WEB, `web ${width}`);
  });

test('k-query-context-args native at 375 px: a list reads the mode chosen in the shell', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  await run(page, NATIVE, 'native');
});

test('PERM-0349 web: the help panel shows the number of the mode the app is in', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page, WEB);
  await marked(page, 'online');
  const help = async (phone: string) => {
    await page.getByRole('link', { name: 'Help' }).or(page.getByRole('button', { name: 'Help' })).first().click();
    await expect(page.getByRole('dialog').getByRole('link', { name: phone }), "HELP MODE: ANOTHER MODE'S NUMBER SHOWS").toBeVisible();
    await page.keyboard.press('Escape');
  };
  await help('+33 5 55 55 55 55');
  await page.getByRole('navigation', { name: 'Mode' }).getByRole('link', { name: 'In person' }).click();
  await marked(page, 'in_person');
  await help('+33 1 23 45 67 89');
});
