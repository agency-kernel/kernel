// The people directory in the browser: the create form's tutor picker searched as the user types, the staff directory
// page, and the calendar's items past midnight. Documents are compiled here with the dialog and the page added
// (test/session-create.ts, test/directory.ts) and served with page.route; the records API is mocked, and the people
// list's route answers from the directory fixture (test/people-fixture.ts) with a total and a hidden count the UI must
// never show. The build itself holds no fixture: it reads the route.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { addDirectoryPage, DIRECTORY_PAGE_ID } from '../directory';
import { readFileSync, readdirSync } from 'node:fs';
import { addSessionCreate } from '../session-create';
import { fixtureAnswer, PEOPLE_ENTITY, queryOfUrl } from '../people-fixture';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { DEV, WEB } from './util';

test.use({ timezoneId: 'Europe/London', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const occ = (id: string, title: string, starts_at: string, ends_at: string) => ({ id, title, starts_at, ends_at, status: 'planned', time_zone: 'Europe/Paris', version: 1, _can: {} });

/** Every page of oakridge with the dialog and the directory page added, for `roles`; the records API mocked. */
async function setUp(page: Page, roles: string[], rows: Record<string, any[]> = {}, people: { none?: boolean; extraTutors?: number } = {}) {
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
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    asked.push(`${u.pathname}${u.search}`);
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === PEOPLE_ENTITY && !id) {
      if (people.none) return json(route, 200, { items: [], total: 0, can: {} });
      const a = fixtureAnswer(queryOfUrl(entity, u.searchParams))!;
      // more tutors than a page holds, after the fixture's own
      const extra = Array.from({ length: u.searchParams.get('f.kind') === 'tutor' ? (people.extraTutors ?? 0) : 0 }, (_, i) => ({ id: `00000000-0000-4000-8000-0000000e${String(i).padStart(4, '0')}`, display_name: `Zed Extra ${String(i).padStart(2, '0')}`, kind: 'tutor', site_label: null }));
      if (!extra.length) return json(route, 200, a);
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
const open = (page: Page, roles: string, hash: string, base = WEB) => page.goto(`${base}/?tenant=${TENANT}&roles=${roles}&client=web-1&locale=en&token=t#/${hash}`);

test('the tutor picker searches the directory as the user types; the choice stays when a later search leaves it out', async ({ page }) => {
  for (const base of [WEB, DEV]) {
    await setUp(page, ['coordinator']);
    await open(page, 'coordinator', 'page.sessions?new=1', base);
    const f = page.getByRole('form', { name: 'New session' });
    const tutor = f.locator('[data-input="provider_id"]');
    await expect(tutor.locator('option')).toHaveCount(4);
    await tutor.getByRole('searchbox', { name: 'Search: Tutor' }).fill('cleo');
    await expect(tutor.locator('option')).toHaveText(['Choose…', 'Cleo Placeholder · South site']);
    await tutor.locator('select').selectOption({ label: 'Cleo Placeholder · South site' });
    await tutor.getByRole('searchbox').fill('ada');
    // Ada is listed; Cleo, chosen, stays chosen and shown
    await expect(tutor.locator('option')).toHaveText(['Choose…', 'Cleo Placeholder', 'Ada Example · North site']);
    await expect(tutor.locator('select')).toHaveValue('00000000-0000-4000-8000-00000000a003');
    await tutor.getByRole('searchbox').fill('nobody here');
    await expect(tutor.locator('[data-none]')).toHaveText('No match.');
    // a learner is never offered as a tutor: the query's kind wins
    await tutor.getByRole('searchbox').fill('learner');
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
  const dir = new URL('../../out/web/assets/', import.meta.url).pathname;
  const bundle = readdirSync(dir).filter((f) => f.endsWith('.js')).map((f) => readFileSync(dir + f, 'utf8')).join('\n');
  for (const name of ['Ada Example', 'Edda Test', 'Finn Learner']) expect(bundle.includes(name), name).toBe(false);
  // with the route answering nobody, the picker and the directory say so, unsearched
  await setUp(page, ['coordinator'], {}, { none: true });
  await open(page, 'coordinator', 'page.sessions?new=1');
  const tutor = page.getByRole('form', { name: 'New session' }).locator('[data-input="provider_id"]');
  await expect(tutor.locator('option')).toHaveText(['Choose…']);
  await expect(tutor.locator('[data-none]')).toHaveText('Nobody to show.');
  await open(page, 'coordinator', DIRECTORY_PAGE_ID);
  await expect(page.locator('[data-node="staff"] [data-none]')).toHaveText('Nobody to show.');
});

test('Enter in a picker\'s search box searches; it never submits the create form', async ({ page }) => {
  const { asked } = await setUp(page, ['coordinator']);
  await open(page, 'coordinator', 'page.sessions?new=1');
  const f = page.getByRole('form', { name: 'New session' });
  const search = f.locator('[data-input="provider_id"]').getByRole('searchbox');
  await search.fill('bram');
  await search.press('Enter');
  await expect(f.locator('[data-input="provider_id"] option')).toHaveText(['Choose…', 'Bram Sample · North site']);
  await page.waitForTimeout(300);
  expect(asked.filter((p) => p.startsWith('/v1/occurrences'))).toEqual([]);
  await expect(f.locator('.ff-error, [data-refusals]')).toHaveCount(0);
});

test('"More" reads the next page while one follows, and is hidden while a new search loads', async ({ page }) => {
  await setUp(page, ['coordinator'], {}, { extraTutors: 25 });
  await open(page, 'coordinator', 'page.sessions?new=1');
  const tutor = page.getByRole('form', { name: 'New session' }).locator('[data-input="provider_id"]');
  // 3 fixture tutors and 25 more: a first page of 20, then the rest
  await expect(tutor.locator('option')).toHaveCount(21);
  const more = tutor.getByRole('button', { name: 'More' });
  await more.click();
  await expect(tutor.locator('option')).toHaveCount(29);
  await expect(more).toHaveCount(0);
  // a new search starts again at its first page
  await tutor.getByRole('searchbox').fill('zed');
  await expect(tutor.locator('option')).toHaveCount(21);
  await expect(more).toBeVisible();
});
