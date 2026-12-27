// k-page-calls-family: the calls and the query a family's page uses, as the compiler and the runtime read them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, loadCalls } from '@s4/compiler';
import { createRecordsApi, fixedForm } from '@s4/runtime';
import { addFamilyPage, FAMILY_CALLS, MEETINGS } from '../family-page.ts';
import { bundleFor, core } from './helpers.ts';

const build = (more: (f: any) => void = () => {}) => bundleFor('oakridge-tutoring', (f: any) => (addFamilyPage(f), more(f)));

test('a page may name the family routes, and only a role that may make each call gets it', () => {
  const { bundle, errors } = build();
  assert.deepEqual(errors, []);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const calls = (role: string) => Object.keys((compileScreen(bundle, { roles: [role], size: 'expanded', client, locale: 'en', route: 'page.family' }).doc as any).calls ?? {}).sort();
  assert.deepEqual(calls('tutor'), [...FAMILY_CALLS].sort());
  assert.deepEqual(calls('coordinator'), []);
});

test('CHILD BODY: the child\'s fields go under `fields`, what the page fixes with them; the route\'s own beside', () => {
  const decl = loadCalls()['children.add'] as any;
  const { body, ready } = fixedForm(decl, ['first_name', 'last_name', 'city'], { first_name: 'Lea', last_name: 'Martin', city: '' }, { entity: 'individual', kind: 'learner' });
  assert.deepEqual(body, { entity: 'individual', fields: { first_name: 'Lea', last_name: 'Martin', kind: 'learner' } }, 'CHILD BODY');
  assert.ok(ready);
  const top = decl.input.filter((i: any) => i.under !== 'fields').map((i: any) => i.name);
  assert.deepEqual(top, ['entity'], 'CHILD BODY: the route ignores a field of the child left beside `entity`');
  assert.ok(!decl.input.some((i: any) => i.name === 'membership_id'), 'the kernel finds the membership: no page names one');
});

test('MEETINGS QUERY: it reads the route\'s own fields and takes no filter', () => {
  const codes = (more: (q: any) => void) => build((f) => more(f.tenant.queries[MEETINGS])).errors.map((e) => `${e.code}:${e.params.field}`);
  assert.deepEqual(codes((q) => q.fields.push('provider_id')), ['ui.query.unknown_field:provider_id'], 'MEETINGS QUERY: a field the route never answers');
  assert.deepEqual(codes((q) => (q.args = { 'f.kind': 'meeting' })), ['ui.query.not_filterable:f.kind'], 'MEETINGS QUERY: a filter the route ignores');
});

test('MEETINGS TABLE: no control the route would ignore', () => {
  const table = (f: any) => f.pages['page.family'].layout.children.find((n: any) => n.id === 'meetings').props;
  const codes = (more: (p: any) => void) => build((f) => more(table(f))).errors.map((e) => `${e.code}:${e.params.control}`);
  for (const [k, v] of [['search', {}], ['export', {}], ['filters', []]] as const) assert.deepEqual(codes((p) => (p[k] = v)), [`ui.query.no_control:${k}`], `MEETINGS TABLE ${k}`);
  assert.ok(codes((p) => (p.columns = [{ field: 'starts_at', sort: true }])).includes('ui.query.no_control:sort'), 'MEETINGS TABLE sort');
});

test('MEETINGS READ: the page asked for, the declared fields only, and a refusal as itself', async () => {
  const items = Array.from({ length: 30 }, (_, n) => ({ id: `m${n}`, title: `Meeting ${n}`, site_id: 's1' }));
  const read = async (args: Record<string, string>, answer: Response) => {
    const real = globalThis.fetch;
    globalThis.fetch = (async () => answer) as any;
    try {
      const tenant = { tenant: 't', commands: [], queries: { [MEETINGS]: { entity: 'occurrence', kind: 'bookings' as const, fields: ['id', 'title'] } } };
      return await createRecordsApi(tenant, ['tutor'], 'http://api.test', 't').query(MEETINGS, args);
    } finally {
      globalThis.fetch = real;
    }
  };
  const second = await read({ offset: '25', limit: '25' }, new Response(JSON.stringify({ items })));
  assert.deepEqual([second.rows.map((r) => r.id), second.total], [['m25', 'm26', 'm27', 'm28', 'm29'], 30], 'MEETINGS READ: the second page');
  assert.deepEqual(second.rows[0], { id: 'm25', title: 'Meeting 25', can: {} }, 'MEETINGS READ: a field the query does not declare reaches no block');
  const refused = await read({}, new Response(JSON.stringify({ code: 'module.off', params: {} }), { status: 404 }));
  assert.equal(refused.error?.code, 'module.off', 'MEETINGS READ: a refusal is not an empty list');
});

test('PLAN BODY: a tutor gives the times of one session; the people, the school and the mode stay the pair\'s', () => {
  const decl = loadCalls()['pairs.plan_session'] as any;
  assert.deepEqual(decl.input.map((i: any) => i.name), ['title', 'starts_at', 'ends_at'], 'PLAN BODY');
  const { body, ready } = fixedForm(decl, ['title', 'starts_at', 'ends_at'], { title: '', starts_at: '', ends_at: '' }, {});
  assert.deepEqual([body, ready], [{}, false], 'PLAN BODY: both times are needed');
});
