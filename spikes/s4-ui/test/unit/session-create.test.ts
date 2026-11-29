// The session create dialog (E1a): one session or a series, posted to the scheduling module's create routes, with a
// live preview (what the series would make, what it would clash with) only where the routes manifest marks the route
// as previewing. A route that ignored `?dry_run=true` would really create, so the flag is the manifest's, never the
// page's. The dialog is not on the sessions page yet: the tests add it (test/session-create.ts).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { parse, stringify } from 'yaml';
import { compileScreen, loadCalls, ROUTES } from '@s4/compiler';
import { conflictsOf, createRecordsApi, summaryOf } from '@s4/runtime';
import { addSessionCreate, CREATE_CALLS } from '../session-create.ts';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const client = core.clients.find((c) => c.id === 'web-1')!;
const sessions = (roles: string[], mutate?: (f: any) => void) => {
  const { bundle, errors } = bundleFor(TENANT, (f) => (addSessionCreate(f), mutate?.(f)));
  return { doc: compileScreen(bundle, { roles, size: 'expanded', client, locale: 'en', route: 'page.sessions' }).doc as any, errors, bundle };
};
const blocks = (doc: any) => {
  const out: Record<string, any> = {};
  const visit = (v: any) => {
    if (Array.isArray(v)) return v.forEach(visit);
    if (!v || typeof v !== 'object') return;
    if (v.type === 'block') out[v.id] = v;
    Object.values(v).forEach(visit);
  };
  visit(doc.root);
  return out;
};
/** The routes manifest with `preview: true` on the given POST routes and on no other write. */
function routesWithPreview(paths: string[]) {
  const reg = parse(readFileSync(ROUTES, 'utf8'));
  for (const r of reg.routes) if (r.method !== 'GET') r.preview = r.method === 'POST' && paths.includes(r.path);
  const dir = mkdtempSync(join(tmpdir(), 'routes-'));
  writeFileSync(join(dir, 'routes.yaml'), stringify(reg));
  return join(dir, 'routes.yaml');
}

test('the create dialog reaches whom may create, with both routes, the pickers and the labels', () => {
  const { doc, errors } = sessions(['coordinator']);
  assert.deepEqual(errors, []);
  const b = blocks(doc);
  assert.equal(b.session_form.props.call, 'occurrences.create');
  assert.equal(b.new_series_form.props.call, 'series.create');
  assert.deepEqual(Object.keys(b.session_form.props.sources).sort(), ['beneficiary_id', 'classroom_id', 'provider_id', 'site_id']);
  assert.equal(b.list.props.create.call, 'occurrences.create');
  assert.equal(doc.calls['occurrences.create'].path, '/v1/occurrences');
  assert.equal(doc.calls['series.create'].path, '/v1/series');
  assert.equal(doc.calls['series.create'].affects, 'occurrences');
  assert.equal(doc.calls['series.create'].conflicts, 'occurrence.conflict');
  assert.equal(doc.strings['call.series.create.summary'], '{count} sessions, from {first} to {last}.');
  assert.equal(doc.strings['call.series.create.rrule.FREQ=WEEKLY;INTERVAL=2'], 'Every other week');
  assert.ok(doc.strings['form.choose']);
});

test('a role Cedar does not let create gets no button, no form, no route and no label', () => {
  const { doc } = sessions(['tutor']);
  const b = blocks(doc);
  assert.equal(b.session_form, undefined);
  assert.equal(b.new_series_form, undefined);
  assert.equal(b.list.props.create, undefined);
  for (const id of CREATE_CALLS) {
    assert.equal(doc.calls[id], undefined, id);
    assert.deepEqual(Object.keys(doc.strings).filter((k) => k.startsWith(`call.${id}`)), [], id);
  }
  // the series edit is still theirs
  assert.ok(doc.calls['occurrences.edit']);
});

test('with scheduling off, neither create is sent', () => {
  const { doc } = sessions(['coordinator'], (f) => (f.tenant.modules = f.tenant.modules.filter((m: string) => m !== 'scheduling')));
  for (const id of CREATE_CALLS) assert.equal(doc.calls?.[id], undefined, id);
});

test('a picker whose query Cedar refuses loses its source, and the form stays', () => {
  const { doc } = sessions(['coordinator'], (f) => (f.cedar.roles.coordinator.queries = f.cedar.roles.coordinator.queries.filter((q: string) => q !== 'q.classrooms.list')));
  const b = blocks(doc);
  assert.ok(b.session_form, 'the form is still there');
  assert.equal(b.session_form.props.sources.classroom_id, undefined);
  assert.equal(b.session_form.props.sources.site_id.query, 'q.org_units.list');
  assert.ok(!JSON.stringify(doc).includes('q.classrooms.list'));
});

test('a source is refused unless it feeds a reference input of the call, from a declared query', () => {
  const formOf = (f: any) => f.pages['page.sessions'].layout.children.find((n: any) => n.id === 'creator').children[0].tabs[0].children[0];
  const errs = (m: (f: any) => void) => bundleFor(TENANT, (f) => (addSessionCreate(f), m(f))).errors;
  const src = { query: 'q.org_units.list', value: 'id', label: 'name' };
  assert.ok(errs((f) => (formOf(f).props.sources.title = src)).some((e) => e.code === 'ui.call.unknown_input' && e.params.input === 'title'));
  assert.ok(errs((f) => (formOf(f).props.sources.room = src)).some((e) => e.code === 'ui.call.unknown_input' && e.params.input === 'room'));
  assert.ok(errs((f) => (formOf(f).props.sources.site_id = { ...src, query: 'q.rooms.everything' })).some((e) => e.code === 'ui.ref.unknown_query'));
});

test('a route previews exactly when the routes manifest says so', () => {
  // the manifest as shipped: each call previews as its route declares (the server lane marks the creates and the edit)
  const reg = parse(readFileSync(ROUTES, 'utf8'));
  const declared = (path: string) => reg.routes.find((r: any) => r.method === 'POST' && r.path === path)?.preview === true;
  for (const [id, c] of Object.entries(loadCalls(undefined, ROUTES))) assert.equal(c.preview, declared(c.path), `${id}: as crates/server/routes.yaml declares`);
  // one flag, one route: the others stay off
  const calls = loadCalls(undefined, routesWithPreview(['/v1/series']));
  assert.equal(calls['series.create'].preview, true);
  assert.equal(calls['occurrences.create'].preview, false);
  assert.equal(calls['occurrences.edit'].preview, false);
  for (const [id, c] of Object.entries(loadCalls(undefined, routesWithPreview([])))) assert.equal(c.preview, false, `${id}: no flag, no preview`);
});

test('a dry run is never sent to a route that does not preview; to one that does, only with the flag', async () => {
  const sent: string[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (u: string) => (sent.push(String(u)), new Response('{"occurrences":[]}', { status: 200 }))) as any;
  try {
    const { bundle } = bundleFor(TENANT, (f) => addSessionCreate(f));
    const t = { tenant: TENANT, commands: bundle.files.tenant.commands, cedar: bundle.files.cedar, queries: bundle.files.tenant.queries };
    const api = createRecordsApi(t, ['coordinator'], 'http://api.test', 't');
    // the call as a manifest without the flag declares it
    const decl = { ...core.calls['series.create'], preview: false } as any;
    assert.deepEqual(await api.call('series.create', decl, {}, { title: 'x' }, { dryRun: true }), { ok: false, status: 0, errors: [{ code: 'ui.call.no_preview', params: {} }] });
    assert.deepEqual(sent, [], 'nothing reaches a route that would create for real');
    assert.equal((await api.call('series.create', { ...decl, preview: true }, {}, { title: 'x' }, { dryRun: true })).ok, true);
    assert.equal((await api.call('series.create', { ...decl, preview: true }, {}, { title: 'x' })).ok, true);
    assert.deepEqual(sent, ['http://api.test/v1/series?dry_run=true', 'http://api.test/v1/series']);
  } finally {
    globalThis.fetch = real;
  }
});

test('the preview reads how many sessions and the last one, and the clashes: visible ones, and a bare count of the others', () => {
  const series = core.calls['series.create'] as any;
  const occ = (d: string) => ({ id: d, starts_at: `2027-${d}T16:00:00Z` });
  assert.deepEqual(summaryOf(series, { series: {}, occurrences: [occ('03-01'), occ('01-04'), occ('02-01')] }), { count: 3, first: '2027-01-04T16:00:00Z', last: '2027-03-01T16:00:00Z' });
  assert.equal(summaryOf(series, { items: [] }), null);
  assert.equal(summaryOf(core.calls['occurrences.create'] as any, { occurrences: [] }), null, 'a single create has nothing to count');

  const clash = { id: 'o9', on: ['provider_id', 'classroom_id'], starts_at: '2027-01-04T16:00:00Z', ends_at: '2027-01-04T17:00:00Z' };
  // the refusal (a real write, or a preview refused like one) and a preview answer carrying the same keys
  assert.deepEqual(conflictsOf(series, { code: 'occurrence.conflict', params: { conflicts: [clash], hidden: 2 } }), { visible: [clash], hidden: 2 });
  assert.deepEqual(conflictsOf(series, { params: { occurrences: [], conflicts: [], hidden: 3 } }), { visible: [], hidden: 3 });
  assert.equal(conflictsOf(series, { code: 'series.rrule_invalid', params: {} }), null, 'another refusal');
  assert.equal(conflictsOf(series, { params: { occurrences: [], conflicts: [], hidden: 0 } }), null, 'no clash');
  // nothing more than the count leaks from what the caller may not see, whatever the server adds
  const odd = conflictsOf(series, { code: 'occurrence.conflict', params: { conflicts: [{ ...clash, title: 'private', beneficiary: 'x' }, { on: ['x'] }], hidden: '-4' } });
  assert.deepEqual(odd, { visible: [clash], hidden: 0 });
});
