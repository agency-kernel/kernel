// The people directory in the browser: the create form's tutor picker searched as the user types, the staff directory
// page, and the calendar's items past midnight. Documents are compiled here with the dialog and the page added
// (test/session-create.ts, test/directory.ts) and served with page.route; the records API is mocked, and the people
// list's route answers from the directory fixture (test/people-fixture.ts) with a total and a hidden count the UI must
// never show. The build itself holds no fixture: it reads the route.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { addDirectoryPage, DIRECTORY_PAGE_ID } from '../directory';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { addSessionCreate } from '../session-create';
import { fixtureAnswer, PEOPLE_ENTITY, queryOfUrl } from '../people-fixture';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { DEV, WEB } from './util';
import { signIn } from '../sign-in';

test.use({ timezoneId: 'Europe/London', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const occ = (id: string, title: string, starts_at: string, ends_at: string) => ({ id, title, starts_at, ends_at, status: 'planned', time_zone: 'Europe/Paris', version: 1, _can: {} });

/** Every page of oakridge with the dialog and the directory page added, for `roles`; the records API mocked. */
/** How the people route answers: nobody; `extra` generated people of a kind after the fixture's own; `hold` awaited
 *  before answering a read that searches (a slow server). */
type People = { none?: boolean; extra?: { kind: string; n: number }; hold?: () => Promise<void> };

async function setUp(page: Page, roles: string[], rows: Record<string, any[]> = {}, people: People = {}) {
  const files: any = addDirectoryPage(addSessionCreate(structuredClone(loadTenant(TENANT)), { roles: ['coordinator'] }), roles.filter((r) => r === 'coordinator'));
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles, size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const asked: string[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    asked.push(`${u.pathname}${u.search}`);
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === PEOPLE_ENTITY && !id) {
      if (people.hold && u.searchParams.get('q')) await people.hold();
      if (people.none) return json(route, 200, { items: [], total: 0, can: {} });
      const a = fixtureAnswer(queryOfUrl(entity, u.searchParams))!;
      // more people of a kind than a page holds, after the fixture's own, searched like them
      const kind = u.searchParams.get('f.kind');
      const text = (u.searchParams.get('q') ?? '').toLowerCase();
      const extra = Array.from({ length: people.extra && kind === people.extra.kind ? people.extra.n : 0 }, (_, i) => ({ id: `00000000-0000-4000-8000-0000000e${String(i).padStart(4, '0')}`, display_name: `Zed Extra ${String(i).padStart(2, '0')}`, kind, site_label: null })).filter((x) => x.display_name.toLowerCase().includes(text));
      if (!people.extra || kind !== people.extra.kind) return json(route, 200, a);
      const off = Number(u.searchParams.get('offset') ?? 0);
      const lim = Number(u.searchParams.get('limit') ?? 20);
      const all = [...fixtureAnswer({ ...queryOfUrl(entity, u.searchParams), offset: 0, limit: 1000 })!.items, ...extra];
      return json(route, 200, { ...a, items: all.slice(off, off + lim) });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: rows[entity] ?? [], total: (rows[entity] ?? []).length, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { asked };
}
const open = (page: Page, roles: string, hash: string, base = WEB) => signIn(page, 't').then(() => page.goto(`${base}/?tenant=${TENANT}&roles=${roles}&client=web-1&locale=en#/${hash}`));

test('the tutor picker searches the directory as the user types; the choice stays when a later search leaves it out', async ({ page }) => {
  for (const base of [WEB, DEV]) {
    await setUp(page, ['coordinator']);
    await open(page, 'coordinator', 'page.sessions?new=1', base);
    const f = page.getByRole('form', { name: 'New session' });
    const tutor = f.locator('[data-input="provider_id"]');
    const field = tutor.getByRole('combobox', { name: 'Tutor' });
    await field.click();
    await expect(tutor.getByRole('option')).toHaveCount(3);
    await field.fill('cleo');
    await expect(tutor.getByRole('option')).toHaveText(['Cleo Placeholder · South site']);
    await tutor.getByRole('option').click();
    await expect(field).toHaveValue('Cleo Placeholder');
    await field.fill('ada');
    // Ada is listed; Cleo, chosen, stays chosen and is shown again once the field is left
    await expect(tutor.getByRole('option')).toHaveText(['Ada Example · North site']);
    await field.press('Tab');
    await expect(field).toHaveValue('Cleo Placeholder');
    await field.fill('nobody here');
    await expect(tutor.locator('[data-none]')).toHaveText('No match.');
    // a learner is never offered as a tutor: the query's kind wins
    await field.fill('learner');
    await expect(tutor.locator('[data-none]')).toHaveText('No match.');
    await expect(tutor.locator('[data-refused]')).toHaveCount(0);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  }
});

test('the staff directory lists who the answer holds, searched by name, with no count of anyone else', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  const { asked } = await setUp(page, ['coordinator']);
  await open(page, 'coordinator', DIRECTORY_PAGE_ID);
  await page.locator('.app[data-state="ready"]').waitFor();
  await expect(page.getByRole('link', { name: 'Directory' })).toHaveAttribute('aria-current', 'page');
  const dir = page.locator('[data-node="staff"]');
  await expect(dir.locator('[data-person]')).toHaveCount(2);
  await expect(dir.locator('.directory-name')).toHaveText(['Dev Fictional', 'Edda Test']);
  await expect(dir.locator('[data-person]').first()).toContainText('Staff');
  await expect(dir.locator('[data-person]').first()).toContainText('North site');
  // the fixture's answer has a total and a hidden count: neither shows, nor any "more" control for them
  await expect(dir).not.toContainText(/\d/);
  await expect(dir.locator('.picker-more, [data-narrow]')).toHaveCount(0);
  await dir.getByRole('searchbox', { name: 'Search by name' }).fill('edda');
  await expect(dir.locator('.directory-name')).toHaveText(['Edda Test']);
  await dir.getByRole('searchbox').fill('zz');
  await expect(dir.locator('[data-none]')).toHaveText('No match.');
  // read-only: no write, no form
  await expect(dir.locator('button, form, a')).toHaveCount(0);
  // the people came from the server's route, the page's kind and status fixed by its query
  const reads = asked.filter((p) => p.startsWith(`/v1/records/${PEOPLE_ENTITY}?`));
  expect(reads.length).toBeGreaterThan(0);
  expect(reads.every((p) => p.includes('f.kind=staff') && p.includes('f.status=active'))).toBe(true);
  expect(errors).toEqual([]);
});

test('a role Cedar does not let read the directory gets no link, and the page offers it nothing', async ({ page }) => {
  await setUp(page, ['tutor']);
  await open(page, 'tutor', DIRECTORY_PAGE_ID);
  await page.locator('.app[data-state="ready"]').waitFor();
  await expect(page.getByRole('link', { name: 'Directory' })).toHaveCount(0);
  await expect(page.locator('[data-node="staff"]')).toHaveCount(0);
});

test('a session past midnight shows on every day it spans, its start time on the first', async ({ page }) => {
  await setUp(page, ['coordinator'], {
    occurrence: [
      // 23:30 Paris on 18 March to 01:00 on the 19th
      occ('late', 'Late', '2027-03-18T22:30:00Z', '2027-03-19T00:00:00Z'),
      // until midnight exactly: one day only
      occ('eve', 'Evening', '2027-03-17T21:00:00Z', '2027-03-17T23:00:00Z'),
      // a weekend course, Saturday 20:00 to Monday 02:00 Paris: three days, crossing into the next week
      occ('long', 'Weekend', '2027-03-20T19:00:00Z', '2027-03-22T01:00:00Z'),
    ],
  });
  await open(page, 'coordinator', 'page.calendar?day=2027-03-15');
  const cal = page.locator('[data-node="calendar"]');
  await cal.getByRole('button', { name: 'Week' }).click();
  await expect(cal.locator('.cal-cell').first()).toHaveAttribute('data-day', '2027-03-15');
  await expect(cal.locator('[data-day="2027-03-18"] [data-row="late"]')).toHaveText('23:30 Late');
  await expect(cal.locator('[data-day="2027-03-19"] [data-row="late"]')).toHaveText('Late (continued)');
  await expect(cal.locator('[data-row="eve"]')).toHaveCount(1);
  await expect(cal.locator('[data-day="2027-03-20"] [data-row="long"]')).toHaveText('20:00 Weekend');
  await expect(cal.locator('[data-day="2027-03-21"] [data-row="long"][data-continued]')).toHaveCount(1);
  await cal.getByRole('button', { name: 'Next' }).click();
  // the next week opens with the course's last day, ahead of that day's own items
  await expect(cal.locator('[data-day="2027-03-22"] [data-row="long"]')).toHaveText('Weekend (continued)');
  await expect(cal.locator('[data-row="late"]')).toHaveCount(0);
});

test('the build ships no fixture people: every person shown came from the route', async ({ page }) => {
  // a fresh build of its own: a stale out/web would prove nothing, and file times lie (the asset-name check edits
  // and restores a source between its two builds)
  const root = new URL('../../', import.meta.url).pathname;
  const dir = `${mkdtempSync(join(tmpdir(), 's4-web-'))}/`;
  const built = spawnSync('npx', ['vite', 'build', '-c', 'web/vite.config.ts', '--outDir', dir, '--emptyOutDir', '--logLevel', 'error'], { cwd: root, encoding: 'utf8' });
  expect(built.status, built.stderr).toBe(0);
  const bundle = readdirSync(`${dir}assets`).filter((f) => f.endsWith('.js')).map((f) => readFileSync(`${dir}assets/${f}`, 'utf8')).join('\n');
  expect(bundle.length).toBeGreaterThan(1000);
  for (const name of ['Ada Example', 'Edda Test', 'Finn Learner']) expect(bundle.includes(name), name).toBe(false);
  // with the route answering nobody, the picker and the directory say so, unsearched
  await setUp(page, ['coordinator'], {}, { none: true });
  await open(page, 'coordinator', 'page.sessions?new=1');
  const tutor = page.getByRole('form', { name: 'New session' }).locator('[data-input="provider_id"]');
  await tutor.getByRole('combobox').click();
  await expect(tutor.getByRole('option')).toHaveCount(0);
  await expect(tutor.locator('[data-none]')).toHaveText('Nobody to show.');
  await open(page, 'coordinator', DIRECTORY_PAGE_ID);
  await expect(page.locator('[data-node="staff"] [data-none]')).toHaveText('Nobody to show.');
});

test('Enter in a person\'s field searches; it never submits the create form', async ({ page }) => {
  const { asked } = await setUp(page, ['coordinator']);
  await open(page, 'coordinator', 'page.sessions?new=1');
  const f = page.getByRole('form', { name: 'New session' });
  const search = f.locator('[data-input="provider_id"]').getByRole('combobox');
  await search.fill('bram');
  await search.press('Enter');
  await expect(f.locator('[data-input="provider_id"] [role=option]')).toHaveText(['Bram Sample · North site']);
  await page.waitForTimeout(300);
  expect(asked.filter((p) => p.startsWith('/v1/occurrences'))).toEqual([]);
  await expect(f.locator('.ff-error, [data-refusals]')).toHaveCount(0);
});

/** A gate a test closes to keep the people route's searching reads pending, and opens to let them answer. */
function gate() {
  let open: () => void = () => {};
  let wait: Promise<void> = Promise.resolve();
  return {
    hold: () => wait,
    close: () => (wait = new Promise<void>((ok) => (open = ok))),
    open: () => open(),
  };
}

test('"More" reads the next page while one follows; a new search starts at its first page, read once', async ({ page }) => {
  const { asked } = await setUp(page, ['coordinator'], {}, { extra: { kind: 'tutor', n: 25 } });
  await open(page, 'coordinator', 'page.sessions?new=1');
  const tutor = page.getByRole('form', { name: 'New session' }).locator('[data-input="provider_id"]');
  // 3 fixture tutors and 25 more: a first page of 20, then the rest
  await tutor.getByRole('combobox').click();
  await expect(tutor.getByRole('option')).toHaveCount(20);
  const more = tutor.getByRole('button', { name: 'More' });
  await more.click();
  await expect(tutor.getByRole('option')).toHaveCount(28);
  await expect(more).toHaveCount(0);
  // a new search starts again at its first page, and only that page is read for it (never the larger one first)
  await tutor.getByRole('combobox').fill('zed');
  await expect(tutor.getByRole('option')).toHaveCount(20);
  await expect(more).toBeVisible();
  const zed = asked.filter((p) => p.startsWith(`/v1/records/${PEOPLE_ENTITY}?`) && p.includes('q=zed'));
  expect(zed.map((p) => new URLSearchParams(p.split('?')[1]).get('limit'))).toEqual(['21']);
});

for (const where of ['picker', 'directory'] as const) {
  test(`${where}: "More" is hidden while the search is typed and while its read is pending`, async ({ page }) => {
    const g = gate();
    await setUp(page, ['coordinator'], {}, { extra: { kind: where === 'picker' ? 'tutor' : 'staff', n: 25 }, hold: g.hold });
    await open(page, 'coordinator', where === 'picker' ? 'page.sessions?new=1' : DIRECTORY_PAGE_ID);
    const box = where === 'picker' ? page.getByRole('form', { name: 'New session' }).locator('[data-input="provider_id"]') : page.locator('[data-node="staff"]');
    const more = box.locator('.picker-more');
    const field = box.getByRole(where === 'picker' ? 'combobox' : 'searchbox');
    await field.click();
    await expect(more).toBeVisible();
    g.close();
    await field.fill('zed');
    // within the debounce (read at once, not retried: the pending read would hide it a moment later anyway), the
    // "More" shown would page the previous search
    expect(await more.count()).toBe(0);
    // past it, the new search's read is pending: still nothing to page
    await page.waitForTimeout(600);
    await expect(box).toHaveAttribute('aria-busy', 'true');
    await expect(more).toHaveCount(0);
    g.open();
    await expect(more).toBeVisible();
    await expect(box).not.toHaveAttribute('aria-busy', 'true');
  });
}
