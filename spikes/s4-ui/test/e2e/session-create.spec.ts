// The session create dialog (route-form@1 posting to `POST /v1/occurrences` and `POST /v1/series`) and the series edit
// preview, on documents compiled here with the dialog added (test/session-create.ts) and served with page.route: the
// dialog is not on the sessions page yet. Each compiled call previews only where a test says so (`previewOn`),
// whatever the shipped routes manifest marks, so a test of a route that does not preview stays one. The records API is mocked; the dry run
// answers what the server must answer (docs: the E1a server asks): the create's body, plus `conflicts` and `hidden`.
// Not in CI: the S4 Playwright suite stays manual (s4-checks.yml header), so a change to a planning call's inputs
// (fixtures/core/calls.yaml) reruns this spec by hand (`npm run test:e2e -- test/e2e/session-create.spec.ts`).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { addKindChooser, addSessionCreate } from '../session-create';
import { fixtureAnswer, PEOPLE_ENTITY, queryOfUrl } from '../people-fixture';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { DEV, WEB } from './util';
import { signIn } from '../sign-in';

test.use({ timezoneId: 'Europe/London', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
/** The sessions page as the compiler serves it with the dialog added, the named calls previewing. */
function compiled(previewOn: string[], kinds = false) {
  const calls = structuredClone(core.calls);
  // each call previews only where the test says so, whatever the shipped manifest marks
  for (const id of Object.keys(calls)) calls[id].preview = previewOn.includes(id);
  const files: any = (kinds ? addKindChooser : addSessionCreate)(structuredClone(loadTenant(TENANT)));
  const { bundle } = buildBundle({ ...core, calls }, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const docs = (size: string) => compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: 'page.sessions' }).doc;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  return { docs, data };
}

const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const occ = (id: string, day: string) => ({ id, title: 'Algebra', starts_at: `${day}T16:00:00Z`, ends_at: `${day}T17:00:00Z`, status: 'scheduled', delivery_mode: 'in_person', kind: 'tutorial', series_id: 'se1', time_zone: 'Europe/London', version: 1, _can: { edit: true, cancel: true, move: true } });
const ROWS = [occ('o1', '2026-12-01'), occ('o2', '2026-12-08'), occ('o3', '2026-12-15'), occ('o4', '2026-12-22')];
const MADE = [occ('n1', '2027-01-04'), occ('n2', '2027-01-11'), occ('n3', '2027-01-18')];
const CLASH = { id: 'o9', on: ['provider_id', 'classroom_id'], starts_at: '2027-01-11T16:00:00Z', ends_at: '2027-01-11T17:00:00Z' };
const LISTS: Record<string, any[]> = {
  org_unit: [{ id: 's1', name: 'North site' }],
  classroom: [{ id: 'c1', name: 'Room 1', site_id: 's1' }],
  learner: [{ id: 'p1', first_name: 'Ana', last_name: 'Lee' }, { id: 'p2', first_name: 'Ben', last_name: 'Park' }],
  period: [{ id: 't1', name: 'Autumn term', starts_on: '2026-09-01', ends_on: '2027-06-30' }],
  occurrence: ROWS,
};

type Sent = { path: string; dry: boolean; body: any };
type Answer = { status: number; body: unknown } | Promise<{ status: number; body: unknown }>;
/** The dialog's documents and the records API; `answer` answers each post to a module route (default: what the route
 * makes, and on a dry run a clash the caller sees and two they do not). */
async function setUp(page: Page, opts: { previewOn?: string[]; kinds?: boolean; answer?: (s: Sent, n: number) => Answer | undefined } = {}) {
  const { docs, data } = compiled(opts.previewOn ?? [], opts.kinds ?? false);
  await page.route(`**/docs/${TENANT}/web-1/en/coordinator/page.sessions/*.json`, (route) => json(route, 200, docs(new URL(route.request().url()).pathname.split('/').pop()!.replace('.json', ''))));
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const sent: Sent[] = [];
  await page.route('**/v1/**', async (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (req.method() === 'POST' && (kind === 'occurrences' || kind === 'series')) {
      const s = { path: u.pathname, dry: u.searchParams.get('dry_run') === 'true', body: JSON.parse(req.postData() || '{}') };
      sent.push(s);
      const custom = opts.answer?.(s, sent.length);
      if (custom) {
        const a = await custom;
        return json(route, a.status, a.body);
      }
      if (kind === 'series') return json(route, s.dry ? 200 : 201, { series: { id: 'se2' }, occurrences: MADE, ...(s.dry ? { conflicts: [CLASH], hidden: 2 } : {}) });
      if (entity === 'o3') return json(route, 200, { items: s.body.scope === 'this' ? [ROWS[2]] : ROWS.slice(2), ...(s.dry ? { conflicts: [], hidden: 0 } : {}) });
      return json(route, 201, MADE[0]);
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'history') return json(route, 200, { items: [], truncated: false });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && id) {
      const r = ROWS.find((x) => x.id === id);
      return r ? json(route, 200, r) : json(route, 404, { code: 'record.not_found' });
    }
    // the people list's route answers from the directory fixture
    if (kind === 'records' && entity === PEOPLE_ENTITY) return json(route, 200, fixtureAnswer(queryOfUrl(entity, u.searchParams)));
    if (kind === 'records') return json(route, 200, { items: LISTS[entity] ?? [], total: (LISTS[entity] ?? []).length, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return { sent, posts: (path: string) => sent.filter((s) => s.path === path) };
}

const open = (page: Page, args = 'new=1', base = WEB) => signIn(page, 't').then(() => page.goto(`${base}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.sessions?${args}`));
const form = (page: Page, name: string) => page.getByRole('form', { name });
const pick = (f: ReturnType<typeof form>, name: string, value: string) => f.locator(`[data-input="${name}"] select`).selectOption(value);
// people from the directory fixture (fixtures/directory/people.json), served on the people list's route
const TUTOR = '00000000-0000-4000-8000-00000000a001';
const LEARNER = '00000000-0000-4000-8000-00000000b002';
const type = (f: ReturnType<typeof form>, name: string, value: string) => f.locator(`[data-input="${name}"] input`).fill(value);

async function fillSeries(page: Page, title = 'Algebra') {
  await page.getByRole('tab', { name: 'New series' }).click();
  const f = form(page, 'New series');
  await pick(f, 'site_id', 's1');
  await pick(f, 'provider_id', TUTOR);
  await pick(f, 'beneficiary_id', LEARNER);
  await pick(f, 'period_id', 't1');
  await pick(f, 'classroom_id', 'c1');
  await type(f, 'starts_at', '2027-01-04T16:00');
  await type(f, 'duration_minutes', '60');
  await type(f, 'title', title);
  return f;
}

test('"New session" on the list opens the dialog; pickers fill from their queries', async ({ page }) => {
  await setUp(page);
  await open(page, '');
  const create = page.locator('[data-create="occurrences.create"]');
  await expect(create).toHaveText('New session');
  await create.click();
  await expect(page).toHaveURL(/new=1/);
  const f = form(page, 'New session');
  await expect(f.locator('[data-input="site_id"] option')).toHaveText(['Choose…', 'North site']);
  await expect(f.locator('[data-input="classroom_id"] option')).toHaveText(['Choose…', 'Room 1']);
  // the tutor and learner pickers read the people directory, one kind each
  await expect(f.locator('[data-input="provider_id"] option')).toHaveText(['Choose…', 'Ada Example · North site', 'Bram Sample · North site', 'Cleo Placeholder · South site']);
  await expect(f.locator('[data-input="beneficiary_id"] option')).toHaveText(['Choose…', 'Finn Learner · North site', 'Gia Learner · South site', 'Hal Learner · North site']);
  await expect(f).not.toHaveAttribute('data-preview', /.*/);
  await page.getByRole('tab', { name: 'New series' }).click();
  // G17: the series' period picks from the records list of periods
  await expect(form(page, 'New series').locator('[data-input="period_id"] option')).toHaveText(['Choose…', 'Autumn term']);
});

test('series preview: how many sessions and until when, the visible clash linked, the others only counted', async ({ page }) => {
  const api = await setUp(page, { previewOn: ['series.create'] });
  await open(page);
  const f = await fillSeries(page);
  await expect(f.locator('[data-summary]')).toHaveText('3 sessions, from January 4, 2027 to January 18, 2027.');
  const clashes = f.locator('[data-conflicts]');
  await expect(clashes).toContainText('Some sessions clash with bookings:');
  await expect(clashes.locator('li')).toHaveCount(1);
  const link = clashes.locator('[data-conflict="o9"] a');
  await expect(link).toHaveAttribute('href', /#\/page\.sessions\?id=o9$/);
  await expect(link).toContainText('Tutor, Room');
  await expect(clashes.locator('[data-hidden]')).toHaveText('2 more you cannot see.');
  // every request so far was a dry run, with what the create takes
  const posts = api.posts('/v1/series');
  expect(posts.length).toBeGreaterThan(0);
  expect(posts.every((s) => s.dry)).toBe(true);
  expect(posts.at(-1)!.body).toEqual({ site_id: 's1', provider_id: TUTOR, beneficiary_id: LEARNER, period_id: 't1', classroom_id: 'c1', title: 'Algebra', starts_at: '2027-01-04T16:00:00.000Z', duration_minutes: 60, rrule: 'FREQ=WEEKLY' });
  await expect(f).toHaveAttribute('data-preview', 'ok');
  // saving is the one real create; its answer stands in for the preview, which goes back to idle
  await f.getByRole('button', { name: 'Save' }).click();
  await expect(f.locator('[data-notice="saved"]')).toHaveText('Series created: 3 sessions.');
  await expect(f).toHaveAttribute('data-preview', 'idle');
  await expect(f.locator('[data-summary]')).toHaveCount(0);
  expect(api.posts('/v1/series').filter((s) => !s.dry)).toHaveLength(1);
});

test('a route the manifest does not mark as previewing is never asked for a dry run', async ({ page }) => {
  const api = await setUp(page);
  await open(page);
  const f = await fillSeries(page);
  await expect(f).not.toHaveAttribute('data-preview', /.*/);
  await page.waitForTimeout(800);
  expect(api.sent).toEqual([]);
  await expect(f.locator('[data-summary]')).toHaveCount(0);
  await f.getByRole('button', { name: 'Save' }).click();
  await expect(f.locator('[data-notice="saved"]')).toBeVisible();
  expect(api.sent.map((s) => [s.path, s.dry])).toEqual([['/v1/series', false]]);
});

test('the latest change wins: a late answer to an earlier preview is not shown', async ({ page }) => {
  let release!: () => void;
  const late = new Promise<void>((ok) => (release = ok));
  await setUp(page, {
    previewOn: ['series.create'],
    answer: (s) => {
      if (!s.dry) return undefined;
      if (s.body.title === 'First') return late.then(() => ({ status: 200, body: { occurrences: [...MADE, occ('n4', '2027-01-25'), occ('n5', '2027-02-01')], conflicts: [], hidden: 0 } }));
      return { status: 200, body: { occurrences: MADE.slice(0, 2), conflicts: [], hidden: 0 } };
    },
  });
  await open(page);
  const f = await fillSeries(page, 'First');
  await expect(f).toHaveAttribute('data-preview', 'pending');
  await type(f, 'title', 'Second');
  await expect(f.locator('[data-summary]')).toHaveText('2 sessions, from January 4, 2027 to January 11, 2027.');
  release();
  await page.waitForTimeout(500);
  await expect(f.locator('[data-summary]')).toHaveText('2 sessions, from January 4, 2027 to January 11, 2027.');
});

test('one session: a clash refused on save is listed, the hidden ones counted; a bad end shows at the end', async ({ page }) => {
  await setUp(page, {
    answer: (s, n) =>
      n === 1
        ? { status: 409, body: { code: 'occurrence.conflict', params: { conflicts: [CLASH], hidden: 1 } } }
        : { status: 422, body: { code: 'occurrence.ends_before_start', params: {} } },
  });
  await open(page);
  const f = form(page, 'New session');
  await pick(f, 'site_id', 's1');
  await pick(f, 'provider_id', TUTOR);
  await pick(f, 'beneficiary_id', LEARNER);
  await type(f, 'title', 'Algebra');
  await type(f, 'starts_at', '2027-01-11T16:00');
  await type(f, 'ends_at', '2027-01-11T17:00');
  await f.getByRole('button', { name: 'Save' }).click();
  const clashes = f.locator('[data-conflicts]');
  await expect(clashes.locator('[data-conflict="o9"]')).toContainText('Tutor, Room');
  await expect(clashes.locator('[data-hidden]')).toHaveText('1 more you cannot see.');
  // the conflict code itself is not repeated as a message
  await expect(f.locator('[data-refusals]')).toHaveCount(0);
  await f.getByRole('button', { name: 'Save' }).click();
  await expect(f.locator('[data-input="ends_at"] .ff-error')).toHaveText('The session must end after it starts.');
  await expect(clashes).toHaveCount(0);
});

test('series edit preview: how many sessions the edit changes and the last one, on the dev server too', async ({ page }) => {
  for (const base of [WEB, DEV]) {
    const api = await setUp(page, { previewOn: ['occurrences.edit'] });
    await open(page, 'edit=o3', base);
    const f = form(page, 'Edit the series');
    await expect(f).toHaveAttribute('data-preview', 'idle');
    await f.getByLabel('This and the following sessions').check();
    await expect(f.locator('[data-summary]')).toHaveText('Sessions it changes: 2, the last on December 22, 2026.');
    expect(api.posts('/v1/occurrences/o3/edit').every((s) => s.dry && s.body.scope === 'following')).toBe(true);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  }
});

test('G56: each chooser option creates a session of its kind, asking only its inputs, its kind fixed', async ({ page }) => {
  const { posts } = await setUp(page, { kinds: true });
  const inputs = (f: ReturnType<typeof form>) => f.locator('[data-input]').evaluateAll((els) => els.map((e) => e.getAttribute('data-input')));
  // engagement_id: the pair, an optional ref (G-PCB-11), picked here or fixed by a pair page
  const common = ['site_id', 'provider_id', 'beneficiary_id', 'classroom_id', 'engagement_id', 'title', 'starts_at', 'ends_at'];
  for (const [option, kind, meeting, own] of [
    ['one_to_one', 'tutorial', undefined, []],
    ['information', 'meeting', 'information', ['audience', 'max_participants', 'theme_id']],
    ['field_event', 'field_event', undefined, ['max_participants', 'theme_id', 'event_type_id', 'activity_id', 'budget_other']],
  ] as const) {
    await open(page, '');
    await page.locator(`[data-node="kinds"] [data-option="${option}"]`).click();
    await expect(page).toHaveURL(new RegExp(`kind=${kind}`));
    const f = form(page, 'New session');
    // the kind (and a meeting's type) is not an input of the form: only that kind's inputs are asked
    await expect.poll(() => inputs(f)).toEqual([...common, ...own, 'delivery_mode']);
    await pick(f, 'site_id', 's1');
    await pick(f, 'provider_id', TUTOR);
    await pick(f, 'beneficiary_id', LEARNER);
    await type(f, 'title', `A ${option}`);
    await type(f, 'starts_at', '2027-01-04T16:00');
    await type(f, 'ends_at', '2027-01-04T17:00');
    if (own.includes('max_participants' as never)) await type(f, 'max_participants', '12');
    const before = posts('/v1/occurrences').filter((s) => !s.dry).length;
    await f.getByRole('button', { name: 'Save' }).click();
    await expect.poll(() => posts('/v1/occurrences').filter((s) => !s.dry).length).toBe(before + 1);
    const body = posts('/v1/occurrences').filter((s) => !s.dry).at(-1)!.body;
    expect(body.kind, 'G56: the kind of the option is sent').toBe(kind);
    expect(body.meeting_type).toBe(meeting);
    expect(body.title).toBe(`A ${option}`);
    if (own.includes('max_participants' as never)) expect(body.max_participants).toBe(12);
    for (const k of ['audience', 'budget_other', 'event_type_id']) if (!own.includes(k as never)) expect(k in body, `${option}: ${k} is not sent`).toBe(false);
  }
});
