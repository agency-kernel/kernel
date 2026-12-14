// weekly-grid@1 (block B4) on one person's availability, end to end against the real kernel API (G80). The weekly
// page (test/weekly-grid.ts: the grid over `availability`, bound to `params.party` and `params.site`) is added to
// agency A and compiled as the product app compiles (every block in, no compile-time access answers); every `/v1`
// call reaches the seeded server. Windows are keyed by the person's linked user (`availability.party_id`): a tutor
// just created has none, so the grid reads nothing and says to link one first; once linked, a manager adds a window
// on the grid and removes it; a reader the server does not let write (the tutor
// themselves) sees the same windows read-only.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { signIn } from '../sign-in';
import { addWeeklyPage, WEEKLY_PAGE_ID } from '../weekly-grid';

test.use({ timezoneId: 'Europe/Paris', locale: 'en-GB' });

type Seeded = Record<string, { tokens: Record<string, string>; ids: Record<string, string> }>;
const TENANT = 'oakridge-tutoring';
const seeded = (): Seeded => JSON.parse(readFileSync(new URL('../../out/seeded.json', import.meta.url), 'utf8'));

async function withWeekly(page: Page) {
  const files: any = addWeeklyPage(structuredClone(loadTenant(TENANT)), ['manager', 'tutor']);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    const doc = compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }, { unsafeMutation: 'allow_all' }).doc;
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(doc) });
  });
  // The served tenant data names its queries, commands and role grants; the weekly page's are added there too.
  await page.route(`**/data/${TENANT}.json`, async (route) => {
    const res = await route.fetch();
    const data = await res.json();
    data.queries = { ...(data.queries ?? {}), ...files.tenant.queries };
    data.commands = files.tenant.commands;
    data.cedar = files.cedar;
    return route.fulfill({ response: res, body: JSON.stringify(data) });
  });
}

async function open(page: Page, role: string, party: string, site: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await signIn(page, seeded()[TENANT].tokens[role]);
  await page.goto(`/?tenant=${TENANT}&roles=${role}&client=web-1&locale=en#/${WEEKLY_PAGE_ID}?party=${party}&site=${site}`);
  await page.locator('.app[data-state="ready"]').waitFor();
  return errors;
}

test('G80: a new tutor gets windows once linked; added and removed on the grid; a reader who may not write sees them read-only', async ({ page, request, browser }) => {
  const s = seeded()[TENANT];
  const auth = { authorization: `Bearer ${s.tokens.manager}`, 'content-type': 'application/json' };
  // A tutor just created: no linked user yet.
  const made = await request.post('/v1/records/individual', { headers: auth, data: { site_id: s.ids.north, kind: 'tutor', first_name: 'Wen', last_name: `Grid${Date.now().toString(36)}` } });
  expect(made.status(), await made.text()).toBe(201);
  const person = await made.json();
  expect(person.actor_id ?? null).toBeNull();
  await withWeekly(page);
  let errors = await open(page, 'manager', person.actor_id ?? '', s.ids.north);
  const grid = page.getByRole('region', { name: 'Weekly times' });
  await expect(grid.getByRole('note')).toBeVisible();
  await expect(grid.locator('table')).toHaveCount(0);

  // Linked to its user (the seeded tutor), the grid reads and writes that user's windows.
  const linked = await request.patch(`/v1/records/individual/${person.id}`, { headers: auth, data: { actor_id: s.ids.tutor, version: person.version } });
  expect(linked.status(), await linked.text()).toBe(200);
  const party = s.ids.tutor;
  const windows = async () =>
    (await (await request.get(`/v1/records/availability?f.party_id=${party}&limit=100`, { headers: auth })).json()).items.filter((w: any) => w.status === 'active');
  const before = await windows();
  errors = errors.concat(await open(page, 'manager', party, s.ids.north));
  await expect(grid.locator('table')).toBeVisible();
  // Monday 08:00 to 09:00 (two cells), then Add. Cells are named "<day label> <from>–<to>: <state>".
  const meta = await (await request.get('/v1/meta/availability?locale=en', { headers: auth })).json();
  const mon: string = meta.fields.find((f: any) => f.name === 'weekday').options.find((o: any) => o.value === 'mon').label;
  const cell = (from: string, to: string, state: string) => grid.getByRole('button', { name: `${mon} ${from}–${to}: ${state}` });
  const free = (await windows()).every((w: any) => !(w.weekday === 'mon' && w.start_minute < 540 && w.end_minute > 480));
  expect(free, 'Monday 08:00-09:00 is free for the seeded tutor').toBe(true);
  await cell('08:00', '08:30', 'free').click();
  await cell('08:30', '09:00', 'free').click();
  await grid.getByRole('button', { name: 'Add' }).click();
  await expect.poll(async () => (await windows()).length).toBe(before.length + 1);
  const added = (await windows()).find((w: any) => w.weekday === 'mon' && w.start_minute === 480);
  expect(added).toMatchObject({ party_id: party, site_id: s.ids.north, end_minute: 540 });

  // A reader the server does not let write (the tutor: they read their own windows, planners and coordinators set
  // them) sees the window, and no write is offered.
  const other = await browser.newPage();
  await withWeekly(other);
  const list = await (await request.get(`/v1/records/availability?f.party_id=${party}&limit=1`, { headers: { authorization: `Bearer ${s.tokens.tutor}` } })).json();
  expect(list.can?.create).not.toBe(true);
  const otherErrors = await open(other, 'tutor', party, s.ids.north);
  const ro = other.getByRole('region', { name: 'Weekly times' });
  await expect(ro.locator('td.wg-set').first()).toBeVisible();
  await expect(ro.getByRole('button')).toHaveCount(0);
  expect(otherErrors).toEqual([]);
  await other.close();

  // The manager removes it on the grid.
  await cell('08:00', '08:30', '08:00–09:00').click();
  await grid.getByRole('button', { name: 'Remove' }).click();
  await expect.poll(async () => (await windows()).length).toBe(before.length);
  expect(errors).toEqual([]);
});
