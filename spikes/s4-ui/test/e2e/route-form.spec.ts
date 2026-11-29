// The series edit dialog (route-form@1 posting to the scheduling module's `POST /v1/occurrences/{id}/edit`), on the
// records API mocked with page.route: each of the three scopes sends what the handler reads (crates/server/src/api.rs
// `EditBody`), the day only for "this session"; every refusal of the edit (crates/mod-occurrences/src/series.rs and
// packs/core/reasons.yaml) is shown at the input it is about, or above the form.
import { test, expect, type Page, type Route } from '@playwright/test';
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { DEV, WEB } from './util';

const PACKS = new URL('../../../../packs/', import.meta.url).pathname;
const i18n: Record<string, string> = {};
const blueprints: Record<string, any> = {};
for (const p of readdirSync(PACKS)) {
  const t = join(PACKS, p, 'i18n', 'en.yaml');
  if (existsSync(t)) Object.assign(i18n, parse(readFileSync(t, 'utf8')));
  const d = join(PACKS, p, 'blueprints');
  if (existsSync(d)) for (const f of readdirSync(d)) {
    const b = parse(readFileSync(join(d, f), 'utf8'), { merge: true });
    blueprints[b.entity] = b;
  }
}
const label = (k: string) => i18n[k] ?? k;
function meta(entity: string) {
  const b = blueprints[entity];
  return {
    entity, label: label(b.label), display: b.display ?? null, status_field: b.lifecycle?.field ?? null,
    fields: (b.fields ?? []).map((f: any) => ({ name: f.name, type: String(f.type), nullable: !!f.nullable, required: false, label: label(f.label), rules: f.rules ?? {}, ref: f.ref ?? null, label_column: null, options: (f.rules?.options ?? []).map((v: string) => ({ value: v, label: v })) })),
    states: (b.lifecycle?.states ?? []).map((s: any) => ({ value: s.id, label: label(s.label) })),
    commands: Object.fromEntries(Object.entries(b.commands ?? {}).map(([n, c]: [string, any]) => [n, { label: label(c.label), from: c.from ?? [], fields: c.fields ?? [], inputs: [] }])),
    list: { search: b.list?.search ?? [], filter: b.list?.filter ?? [], sort: b.list?.sort ?? [], default_sort: b.list?.default_sort ?? null },
  };
}

const row = (id: string, day: number) => ({ id, title: 'Algebra', starts_at: `2026-12-${String(day).padStart(2, '0')}T14:00:00Z`, ends_at: `2026-12-${String(day).padStart(2, '0')}T15:00:00Z`, status: 'scheduled', delivery_mode: 'in_person', kind: 'tutorial', series_id: 'se1', time_zone: 'Europe/London', version: 1, _can: { edit: true, cancel: true, move: true } });
const ROWS = [row('o1', 1), row('o2', 8), row('o3', 15), row('o4', 22)];

type Answer = { status: number; body: unknown };
/** The records API, and the edit route answering `answer(body)` (default: the occurrences it changed). With `hold`,
 * each edit waits until `release()`. */
async function mockApi(page: Page, opts: { answer?: (body: any, n: number) => Answer; hold?: boolean } = {}) {
  const posted: { path: string; body: any }[] = [];
  let release!: () => void;
  const gate = new Promise<void>((ok) => (release = ok));
  const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  await page.route('**/v1/**', async (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (req.method() === 'POST' && kind === 'occurrences' && id === 'edit') {
      const body = JSON.parse(req.postData() || '{}');
      posted.push({ path: u.pathname, body });
      if (opts.hold) await gate;
      const scope = body.scope;
      const changed = scope === 'this' ? [ROWS[2]] : scope === 'following' ? ROWS.slice(2) : ROWS;
      const a = opts.answer?.(body, posted.length) ?? { status: 200, body: { items: changed } };
      return json(route, a.status, a.body);
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'history') return json(route, 200, { items: [], truncated: false });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && id) {
      const r = ROWS.find((x) => x.id === id);
      return r ? json(route, 200, r) : json(route, 404, { code: 'record.not_found' });
    }
    if (kind === 'records' && entity === 'occurrence') return json(route, 200, { items: ROWS, total: ROWS.length, can: { create: false } });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return { posted, release };
}

const open = (page: Page, args = 'edit=o3', role = 'coordinator', base = WEB) => page.goto(`${base}/?tenant=oakridge-tutoring&roles=${role}&client=web-1&locale=en&token=t#/page.sessions?${args}`);
const form = (page: Page) => page.getByRole('form', { name: 'Edit the series' });
const input = (page: Page, name: string) => form(page).locator(`[data-input="${name}"]`);
const save = (page: Page) => form(page).getByRole('button', { name: 'Save' });

test('this session only: moved to another day and time, nothing else sent', async ({ page }) => {
  const api = await mockApi(page);
  await open(page);
  await expect(form(page).getByRole('radio', { name: 'This session only' })).toBeChecked();
  await form(page).getByLabel('Move to the day').fill('2026-12-16');
  await form(page).getByLabel('Start time').fill('15:30');
  await save(page).click();
  await expect(form(page).locator('[data-notice]')).toHaveText('Sessions changed: 1.');
  expect(api.posted).toEqual([{ path: '/v1/occurrences/o3/edit', body: { scope: 'this', date: '2026-12-16', local_time: '15:30:00' } }]);
});

test('this and the following sessions: the day is not offered, the new time and duration are sent', async ({ page }) => {
  const api = await mockApi(page);
  await open(page);
  // a day typed for this session only is dropped once the scope widens
  await form(page).getByLabel('Move to the day').fill('2026-12-16');
  await form(page).getByRole('radio', { name: 'This and the following sessions' }).check();
  await expect(input(page, 'date')).toHaveCount(0);
  await form(page).getByLabel('Start time').fill('16:00');
  await form(page).getByLabel('Duration (minutes)').fill('90');
  await save(page).click();
  await expect(form(page).locator('[data-notice]')).toHaveText('Sessions changed: 2.');
  expect(api.posted).toEqual([{ path: '/v1/occurrences/o3/edit', body: { scope: 'following', local_time: '16:00:00', duration_minutes: 90 } }]);
});

test('every session of the series: a new title for all of them', async ({ page }) => {
  const api = await mockApi(page);
  await open(page);
  await form(page).getByRole('radio', { name: 'Every session of the series' }).check();
  await form(page).getByLabel('Title').fill('Algebra B');
  await save(page).click();
  await expect(form(page).locator('[data-notice]')).toHaveText('Sessions changed: 4.');
  expect(api.posted).toEqual([{ path: '/v1/occurrences/o3/edit', body: { scope: 'all', title: 'Algebra B' } }]);
});

test('the guards of a move show where they apply: a closed day at the day, a duration at the duration, the rest above', async ({ page }) => {
  const answers: Answer[] = [
    { status: 409, body: { code: 'occurrence.closed_day', params: { day: '2026-12-25' } } },
    { status: 422, body: { code: 'series.duration_range', params: { min: 15, max: 480 } } },
    { status: 409, body: { code: 'series.edit_past', params: { earliest: '2026-11-29T10:00:00' } } },
    { status: 409, body: { code: 'occurrence.conflict', params: { conflicts: '[]', hidden: 1 } } },
    { status: 409, body: { code: 'series.not_in_series', params: {} } },
  ];
  const api = await mockApi(page, { answer: (_b, n) => answers[n - 1] });
  await open(page);
  await form(page).getByLabel('Move to the day').fill('2026-12-25');
  await save(page).click();
  await expect(input(page, 'date').getByRole('alert')).toHaveText('2026-12-25 is a closed day.');
  await expect(form(page).locator('[data-notice]')).toHaveCount(0);
  // a change clears the refusals; the next answer names the duration
  await form(page).getByLabel('Move to the day').fill('2026-12-23');
  await expect(form(page).getByRole('alert')).toHaveCount(0);
  await form(page).getByLabel('Duration (minutes)').fill('600');
  await save(page).click();
  await expect(input(page, 'duration_minutes').getByRole('alert')).toHaveText('The duration must be between 15 and 480 minutes.');
  await save(page).click();
  await expect(form(page).locator('[data-refusals]')).toHaveText('Sessions before 2026-11-29T10:00:00 cannot be changed.');
  await save(page).click();
  await expect(form(page).locator('[data-refusals]')).toHaveText('The room, the tutor or the learner is already booked at this time (1 hidden).');
  await save(page).click();
  await expect(form(page).locator('[data-refusals]')).toHaveText('This session is not part of a series.');
  expect(api.posted).toHaveLength(5);
});

test('a scope the server refuses to this person (a tutor widening to the series) is said above the form', async ({ page }) => {
  const api = await mockApi(page, { answer: (b) => (b.scope === 'this' ? { status: 200, body: { items: [ROWS[2]] } } : { status: 403, body: { code: 'access.forbidden', params: {} } }) });
  await open(page, 'edit=o3', 'tutor');
  await form(page).getByRole('radio', { name: 'Every session of the series' }).check();
  await form(page).getByLabel('Start time').fill('17:00');
  await save(page).click();
  await expect(form(page).locator('[data-refusals]')).toHaveText('You may not do this.');
  await form(page).getByRole('radio', { name: 'This session only' }).check();
  await save(page).click();
  await expect(form(page).locator('[data-notice]')).toHaveText('Sessions changed: 1.');
  expect(api.posted.map((p) => p.body.scope)).toEqual(['all', 'this']);
});

test('the button on a session of the list opens the dialog for that session', async ({ page }) => {
  const api = await mockApi(page);
  await page.setViewportSize({ width: 1400, height: 900 });
  await open(page, '');
  const r = page.locator('tr', { hasText: '2026' }).nth(1);
  await r.locator('[data-call="occurrences.edit"]').click();
  await expect(form(page)).toBeVisible();
  await expect(page).toHaveURL(/edit=o2/);
  await form(page).getByLabel('Title').fill('Algebra C');
  await save(page).click();
  await expect(form(page).locator('[data-notice]')).toBeVisible();
  expect(api.posted).toEqual([{ path: '/v1/occurrences/o2/edit', body: { scope: 'this', title: 'Algebra C' } }]);
});

test('a double click posts once', async ({ page }) => {
  const api = await mockApi(page, { hold: true });
  await open(page);
  await form(page).getByLabel('Title').fill('Algebra D');
  await save(page).click();
  await save(page).click({ force: true });
  await expect.poll(() => api.posted.length).toBe(1);
  api.release();
  await expect(form(page).locator('[data-notice]')).toHaveText('Sessions changed: 1.');
  expect(api.posted).toHaveLength(1);
});

test('in development (React StrictMode), an answer still lands', async ({ page }) => {
  const api = await mockApi(page);
  await open(page, 'edit=o3', 'coordinator', DEV);
  await form(page).getByLabel('Title').fill('Algebra E');
  await save(page).click();
  await expect(form(page).locator('[data-notice]')).toHaveText('Sessions changed: 1.');
  expect(api.posted).toHaveLength(1);
});

test('switching sessions with the dialog open starts afresh: nothing typed for one is sent for the other, and its late answer is not shown', async ({ page }) => {
  const api = await mockApi(page, { hold: true, answer: (b) => (b.title === 'For o3' ? { status: 409, body: { code: 'series.edit_past', params: { earliest: '2026-11-29T10:00:00' } } } : { status: 200, body: { items: [ROWS[1]] } }) });
  await open(page);
  await form(page).getByRole('radio', { name: 'Every session of the series' }).check();
  await form(page).getByLabel('Start time').fill('17:00');
  await form(page).getByLabel('Title').fill('For o3');
  await save(page).click();
  await expect.poll(() => api.posted.length).toBe(1);
  // another session (a link, back or forward), the dialog still open and o3's save still on its way
  await page.evaluate(() => (location.hash = '#/page.sessions?edit=o2'));
  await expect(page).toHaveURL(/edit=o2/);
  await expect(form(page).getByRole('radio', { name: 'This session only' })).toBeChecked();
  await expect(form(page).getByLabel('Start time')).toHaveValue('');
  await expect(form(page).getByLabel('Title')).toHaveValue('');
  await expect(save(page)).toBeEnabled();
  api.release();
  await expect.poll(() => api.posted.length).toBe(1);
  await page.waitForTimeout(300);
  await expect(form(page).locator('[data-refusals]')).toHaveCount(0);
  await expect(form(page).locator('[data-notice]')).toHaveCount(0);
  await form(page).getByLabel('Title').fill('For o2');
  await save(page).click();
  await expect(form(page).locator('[data-notice]')).toHaveText('Sessions changed: 1.');
  expect(api.posted).toEqual([
    { path: '/v1/occurrences/o3/edit', body: { scope: 'all', local_time: '17:00:00', title: 'For o3' } },
    { path: '/v1/occurrences/o2/edit', body: { scope: 'this', title: 'For o2' } },
  ]);
});
