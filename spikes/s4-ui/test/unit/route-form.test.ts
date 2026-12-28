// Forms posting to a declared module route (route-form@1, call actions): the series edit dialog on the sessions page.
// A call is sent only to whom may make it (Cedar, like a command), only when the tenant declares it and the kernel's
// routes manifest mounts it, and never while its entity's module is off; its route, input and labels reach only the
// documents that still name it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { parse } from 'yaml';
import { buildBundle, compileScreen, loadCalls, loadTenant, ROUTES, validateBundle } from '@s4/compiler';
import { bodyOf, callPath, createRecordsApi, fixedForm, shownInputs, summaryOf } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const CALL = 'occurrences.edit';
const client = core.clients.find((c) => c.id === 'web-1')!;
const sessions = (roles: string[], mutate?: Parameters<typeof bundleFor>[1]) => {
  const { bundle } = bundleFor(TENANT, mutate);
  return compileScreen(bundle, { roles, size: 'expanded', client, locale: 'en', route: 'page.sessions' }).doc as any;
};
/** Every block id and every action naming the call, wherever they sit. */
const found = (doc: any) => {
  const out = { forms: [] as string[], actions: 0 };
  const visit = (v: any) => {
    if (Array.isArray(v)) return v.forEach(visit);
    if (!v || typeof v !== 'object') return;
    if (v.type === 'block' && v.block === 'route-form@1') out.forms.push(v.id);
    if (v.kind === 'route' && v.call === CALL) out.actions++;
    Object.values(v).forEach(visit);
  };
  visit(doc.root);
  return out;
};
const callStrings = (doc: any) => Object.keys(doc.strings ?? {}).filter((k) => k.startsWith('call.'));

test('the series edit reaches whom may edit occurrences, with its route, input and labels', () => {
  for (const role of ['coordinator', 'tutor']) {
    const doc = sessions([role]);
    const f = found(doc);
    assert.deepEqual(f.forms, ['series_form'], `${role}: the form`);
    assert.equal(f.actions, 2, `${role}: a button on each row of the list and on the detail`);
    assert.equal(doc.calls[CALL].method, 'POST');
    assert.equal(doc.calls[CALL].path, '/v1/occurrences/{id}/edit');
    assert.deepEqual(doc.calls[CALL].input.map((i: any) => i.name), ['scope', 'date', 'local_time', 'duration_minutes', 'title']);
    assert.equal(doc.calls[CALL].at['occurrence.closed_day'], 'date');
    assert.equal(doc.strings['call.occurrences.edit.scope.following'], 'This and the following sessions');
  }
});

test('a role Cedar does not let make the call gets no form, no button, no route and no label', () => {
  const noTutor = (f: any) => {
    f.cedar.roles.tutor.calls = [];
  };
  const doc = sessions(['tutor'], noTutor);
  assert.deepEqual(found(doc), { forms: [], actions: 0 });
  assert.deepEqual(doc.calls, {});
  assert.deepEqual(callStrings(doc), []);
  // the rest of the page is still there for them
  assert.ok(JSON.stringify(doc.root).includes('q.sessions.list'));
  // a manager (no occurrence policy) never gets the page's sessions, nor the call
  const { bundle } = bundleFor(TENANT);
  for (const route of Object.keys(bundle.pages)) {
    const d = compileScreen(bundle, { roles: ['manager'], size: 'expanded', client, locale: 'en', route }).doc as any;
    if (d.kind !== 'screen') continue;
    assert.deepEqual(found(d), { forms: [], actions: 0 }, route);
    assert.deepEqual(Object.keys(d.calls).filter((c) => c.startsWith('occurrences.')), [], route);
  }
});

test('a call the tenant does not declare is refused at validation and never sent', () => {
  const { bundle, errors } = bundleFor(TENANT, (f: any) => {
    f.tenant.calls = [];
  });
  assert.ok(errors.some((e) => e.code === 'ui.ref.unknown_call' && e.params.call === CALL), JSON.stringify(errors));
  const doc = compileScreen(bundle, { roles: ['coordinator'], size: 'expanded', client, locale: 'en', route: 'page.sessions' }).doc as any;
  assert.deepEqual(found(doc), { forms: [], actions: 0 });
});

test('a call the routes manifest does not mount is refused at validation and never sent', () => {
  // the core list names a route the server does not declare
  const dir = mkdtempSync(join(tmpdir(), 'calls-'));
  writeFileSync(join(dir, 'calls.yaml'), `${CALL}:\n  method: POST\n  path: /v1/occurrences/{id}/rewrite\n  input: [{ name: scope, type: choice, options: [this] }]\n`);
  const calls = loadCalls(join(dir, 'calls.yaml'));
  assert.equal(calls[CALL].declared, false);
  const { bundle } = buildBundle({ ...core, calls }, structuredClone(loadTenant(TENANT)));
  assert.ok(validateBundle(bundle).some((e) => e.code === 'ui.call.undeclared_route' && e.params.call === CALL));
  const doc = compileScreen(bundle, { roles: ['coordinator'], size: 'expanded', client, locale: 'en', route: 'page.sessions' }).doc as any;
  assert.deepEqual(found(doc), { forms: [], actions: 0 });
});

test('every core call is a route the kernel mounts, with the action and entity Cedar decides', () => {
  const calls = loadCalls(undefined, ROUTES);
  assert.ok(Object.keys(calls).length > 0);
  for (const [id, c] of Object.entries(calls)) assert.ok(c.declared, `${id}: ${c.method} ${c.path} is in crates/server/routes.yaml`);
  assert.deepEqual([calls[CALL].action, calls[CALL].entity], ['edit', 'occurrence']);
});

test('a call sends the inputs its route takes, a list as an array (G-PCW-33, G50)', () => {
  // the routes manifest's own input lists: same names, and the same ones required
  const routes = parse(readFileSync(ROUTES, 'utf8')).routes as any[];
  for (const id of ['pairs.extend', 'pairs.extend_many', 'matching.propose', 'onboarding.step_many']) {
    const c = core.calls[id];
    const r = routes.find((x) => x.method === c.method && x.path === c.path);
    const of = (l: any[]) => l.map((i) => [i.name, i.type, i.required === true, i.options ?? null]);
    assert.deepEqual(of(c.input), of(r.input), id);
  }
  assert.deepEqual([core.calls['matching.accept'].action, core.calls['pairs.extend_many'].preview], ['agree', true]);
  assert.deepEqual(bodyOf(core.calls['pairs.extend_many'].input, { ids: 'p1, p2,', until_on: '2027-06-30' }), { ids: ['p1', 'p2'], until_on: '2027-06-30' });
  // G-PCW-53: a person's onboarding step names the person and the step in its path, and sends no body of its own
  const one = core.calls['onboarding.step'];
  assert.equal(callPath(one.path, { id: 'p1', step: 'validation' }), '/v1/onboarding/p1/steps/validation');
  assert.deepEqual([one.input, callPath(one.path, { id: 'p1' })], [[], null], 'a step is never posted without its name');
});

test('staff can record that someone came to a meeting (G-PCW-67)', () => {
  // the route the kernel mounts for it (k-call-attendance): a call a page can make, Cedar's edit on the meeting
  const came = core.calls['bookings.attendance'];
  assert.ok(came?.declared, 'ATTENDANCE IS NOT A CALL A PAGE CAN MAKE');
  assert.deepEqual([came.action, came.entity, came.preview], ['edit', 'occurrence', true]);
  const r = (parse(readFileSync(ROUTES, 'utf8')).routes as any[]).find((x) => x.method === came.method && x.path === came.path);
  const of = (l: any[]) => l.map((i) => [i.name, i.type, i.required === true]);
  assert.deepEqual(of(came.input), of(r.input), 'ATTENDANCE DOES NOT SEND THE INPUTS ITS ROUTE TAKES');
  // a no is sent as false (taking a confirmation back), never left out
  assert.deepEqual(bodyOf(came.input, { party_id: 'p1', attended: 'false' }), { party_id: 'p1', attended: false });
  // the person's record a confirmation completes is found from the party picked: those refusals are shown on it
  assert.deepEqual(came.at, { 'booking.no_person_record': 'party_id', 'booking.several_person_records': 'party_id' }, 'A PERSON-RECORD REFUSAL IS NOT SHOWN AT THE PERSON');
  // every refusal the handler gives (crates/mod-occurrences/src/booking.rs, attendance) reads as words in each locale,
  // the pack's own words where the pack has them (occurrence.not_open and field.locked are shared with other routes, and
  // the pack's field.locked names a {field} the form has no label for: the spike's own)
  const codes = ['booking.not_bookable', 'occurrence.not_open', 'booking.attendance_day', 'booking.no_person_record', 'booking.several_person_records', 'field.locked'];
  for (const l of ['en', 'fr']) {
    const pack = parse(readFileSync(new URL(`../../../../packs/core/i18n/${l}.yaml`, import.meta.url), 'utf8'));
    for (const k of ['call.bookings.attendance', 'call.bookings.attendance.saved', 'call.bookings.attendance.party_id', 'call.bookings.attendance.attended', ...codes.map((c) => `reason.${c}`)]) {
      assert.ok(core.i18n[l][k], `ATTENDANCE HAS NO WORDS: ${l} ${k}`);
      if (k.startsWith('reason.booking.')) assert.equal(core.i18n[l][k], pack[k], `${l} ${k}: the pack's words`);
    }
  }
});

test('a time of day is typed as a time and sent as its minutes (G-PCW-36)', () => {
  const input = core.calls['matching.propose'].input.filter((i) => i.name.endsWith('_minute'));
  assert.deepEqual(input.map((i) => [i.type, i.widget]), [['int', 'minutes'], ['int', 'minutes']]);
  assert.deepEqual(bodyOf(input, { start_minute: '17:30', end_minute: '24:00' }), { start_minute: 1050, end_minute: 1440 }, 'ROUTE TIME: 17:30 IS NOT SENT AS 1050');
  // not a time yet: sent as typed, so the route refuses it at its input (never a number that was not meant)
  assert.deepEqual(bodyOf(input, { start_minute: '1050', end_minute: '' }), { start_minute: '1050' });
  const dir = mkdtempSync(join(tmpdir(), 'calls-'));
  writeFileSync(join(dir, 'calls.yaml'), `${CALL}:\n  method: POST\n  path: /v1/x\n  input: [{ name: at, type: text, widget: minutes }]\n`);
  assert.throws(() => loadCalls(join(dir, 'calls.yaml')), /widget minutes is for an int input only/, 'ROUTE TIME: A WIDGET ON TEXT');
});

test('a time the page fixes is sent as the minutes it holds, beside a typed one (rev8 #447)', () => {
  const decl = core.calls['matching.propose'];
  const { body } = fixedForm(decl, undefined, { end_minute: '18:45' }, { start_minute: '1050' });
  assert.equal(body.start_minute, 1050, 'ROUTE TIME: A FIXED START IS NOT SENT AS ITS MINUTES');
  assert.equal(body.end_minute, 1125);
  // written as a time of day, or not a time: the widget reads it, never a null (rev5 #461)
  assert.equal(fixedForm(decl, undefined, {}, { start_minute: '17:30' }).body.start_minute, 1050, 'ROUTE TIME: A FIXED 17:30 IS NOT SENT AS 1050');
  assert.equal(fixedForm(decl, undefined, {}, { start_minute: 'abc' }).body.start_minute, 'abc');
});

test('a pair the route refused is not counted as extended', () => {
  const many = core.calls['pairs.extend_many'];
  const refused = { outcome: 'refused', code: 'series.none_for_pair' };
  assert.equal(summaryOf(many, { results: [refused, { outcome: 'ok', items: [] }, refused] })?.count, 1);
  assert.equal(summaryOf(many, { results: [refused] })?.count, 0);
});

test('with the module providing its entity off, the call is never sent', () => {
  const doc = sessions(['coordinator'], (f: any) => {
    f.tenant.modules = (f.tenant.modules ?? []).filter((m: string) => m !== 'scheduling');
  });
  assert.deepEqual(doc.calls ?? {}, {});
  assert.equal(found(doc).actions, 0);
});

test('a route form lays out only inputs the route takes', () => {
  const { errors } = bundleFor(TENANT, (f: any) => {
    f.pages['page.sessions'].layout.children.at(-1).children[0].props.inputs = ['scope', 'cancel'];
  });
  assert.ok(errors.some((e) => e.code === 'ui.call.unknown_input' && e.params.input === 'cancel'), JSON.stringify(errors));
});

test('the form shows the day only for this session, and sends typed values, leaving emptied ones out', () => {
  const decl = core.calls[CALL];
  const names = (v: Record<string, string>) => shownInputs(decl, undefined, v).map((i) => i.name);
  assert.deepEqual(names({ scope: 'this' }), ['scope', 'date', 'local_time', 'duration_minutes', 'title']);
  assert.deepEqual(names({ scope: 'following' }), ['scope', 'local_time', 'duration_minutes', 'title']);
  assert.deepEqual(names({ scope: 'all' }), ['scope', 'local_time', 'duration_minutes', 'title']);
  assert.deepEqual(shownInputs(decl, ['title', 'scope'], { scope: 'this' }).map((i) => i.name), ['title', 'scope']);
  // a day typed under "this", then the scope widened: the day is no longer shown, so it is not sent
  const values = { scope: 'following', date: '2026-12-10', local_time: '16:00', duration_minutes: '90', title: ' ' };
  assert.deepEqual(bodyOf(shownInputs(decl, undefined, values), values), { scope: 'following', local_time: '16:00:00', duration_minutes: 90 });
});

test('a path argument is one plain id segment, or the call is not made', async () => {
  const path = '/v1/occurrences/{id}/edit';
  assert.equal(callPath(path, { id: 'o3' }), '/v1/occurrences/o3/edit');
  assert.equal(callPath(path, { id: '0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b' }), '/v1/occurrences/0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b/edit');
  for (const id of ['', '.', '..', 'a/b', '%2e%2e', '..%2f', 'a?b', 'a#b', ' o3'] as const) assert.equal(callPath(path, { id }), null, JSON.stringify(id));
  assert.equal(callPath(path, {}), null);
  // the API makes no request for such an argument
  const urls: string[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (u: string) => (urls.push(String(u)), new Response('{"items":[]}', { status: 200 }))) as any;
  try {
    const { bundle } = bundleFor(TENANT);
    const t = { tenant: TENANT, commands: bundle.files.tenant.commands, cedar: bundle.files.cedar, queries: bundle.files.tenant.queries };
    const api = createRecordsApi(t, ['coordinator'], 'http://api.test', 't');
    const decl = core.calls[CALL];
    for (const id of ['..', '.', '']) assert.deepEqual(await api.call(CALL, decl, { id }, { scope: 'this' }), { ok: false, status: 0, errors: [{ code: 'record.not_found', params: {} }] });
    assert.deepEqual(urls, []);
    assert.equal((await api.call(CALL, decl, { id: 'o3' }, { scope: 'this' })).ok, true);
    assert.deepEqual(urls, ['http://api.test/v1/occurrences/o3/edit']);
    // a role Cedar refuses makes no request either
    assert.equal((await createRecordsApi(t, ['manager'], 'http://api.test', 't').call(CALL, decl, { id: 'o3' }, {})).ok, false);
    assert.equal(urls.length, 1);
  } finally {
    globalThis.fetch = real;
  }
});
