// Filter bar and saved views: the operator rule (docs/filters.md), the wire form of the bar's state, the compiler's
// target binding (a control is sent only with a target the principal may read), and the validator's contract checks.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, buildBundle, validateBundle, walkDoc } from '@s4/compiler';
import { draftOf, emptyTerm, filterOf, sortParam, viewSort, type Draft } from '@s4/runtime';
import type { ScreenDoc } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

test('operators come from the kernel-generated table, not from a UI copy of the rule', () => {
  const ops = core.records.learner.operators;
  assert.deepEqual(ops.level, ['eq', 'in', 'not_in']);
  assert.deepEqual(ops.group_id, ['eq', 'in', 'not_in', 'is_empty', 'is_not_empty']);
  assert.deepEqual(ops.birth_date, ['range', 'relative', 'is_empty', 'is_not_empty']);
  assert.deepEqual(ops.last_name, ['contains']);
  assert.equal(ops.notes, undefined);
});

test('the bar state is an AND of groups with OR inside, values typed by the field, incomplete terms left out', () => {
  const types: Record<string, string> = { level: 'text', group_ref: 'uuid', born: 'date', n: 'int' };
  const t = (field: string, patch: object) => ({ ...emptyTerm(field), ...patch });
  const draft: Draft = [
    [t('level', { op: 'in', values: ['a', "'; DROP TABLE x; --"] })],
    [t('group_ref', { op: 'eq', value: 'u1' }), t('group_ref', { op: 'is_empty' })],
    [t('born', { op: 'relative', span: 'next_days', n: '30' })],
    [t('n', { op: 'range', from: '3' })],
    [t('level', { op: 'in', values: [] })], // incomplete: no value
    [t('born', { op: 'relative', span: 'last_days', n: '0' })], // incomplete: n < 1
  ];
  const f = filterOf(draft, (x) => types[x]);
  assert.deepEqual(f, {
    and: [
      { field: 'level', op: 'in', values: ['a', "'; DROP TABLE x; --"] },
      { or: [{ field: 'group_ref', op: 'eq', value: 'u1' }, { field: 'group_ref', op: 'is_empty' }] },
      { field: 'born', op: 'relative', span: 'next_days', n: 30 },
      { field: 'n', op: 'range', from: 3 },
    ],
  });
  assert.equal(filterOf([[emptyTerm('level')]], () => 'text'), null);
  // Round trip: a filter the bar wrote (or a saved view) comes back into the bar.
  const back = draftOf(f as any)!;
  assert.deepEqual(filterOf(back, (x) => types[x]), f);
  // Deeper trees than the bar can show are reported (null), not silently flattened.
  assert.equal(draftOf({ and: [{ or: [{ and: [] }] }] } as any), null);
  assert.equal(draftOf({ field: 'x', op: 'teleport' } as any), null);
  assert.deepEqual(viewSort('-last_name'), { field: 'last_name', dir: 'desc' });
  assert.equal(sortParam({ field: 'a', dir: 'asc' }), 'a');
  assert.equal(sortParam('-a'), '-a');
});

const docOf = (b: any, roles: string[]) => compileScreen(b, { roles, size: 'large', client: core.clients[0], locale: 'en', route: 'page.learners' }).doc as ScreenDoc;
const blocks = (doc: ScreenDoc) => {
  const out = new Map<string, any>();
  walkDoc(doc.root, (n) => n.type === 'block' && out.set(n.id, n));
  return out;
};

test('controls are sent only with a target the principal may read, and denied option queries drop their field', () => {
  const t = 'oakridge-tutoring';
  const doc = docOf(bundleFor(t).bundle, ['manager']);
  const b = blocks(doc);
  assert.deepEqual(b.get('filters')?.props.targets, ['list']);
  assert.deepEqual(b.get('views')?.props.targets, ['list']);
  assert.ok(b.get('filters').props.fields.some((f: any) => f.query === 'q.cohorts.list'));
  // The list query is denied: the table goes, and the bar and the views go with it.
  const noList = bundleFor(t, (f) => (f.cedar.roles.manager.queries = f.cedar.roles.manager.queries.filter((q: string) => q !== 'q.learners.list'))).bundle;
  const b2 = blocks(docOf(noList, ['manager']));
  assert.ok(!b2.has('list') && !b2.has('filters') && !b2.has('views'), [...b2.keys()].join(','));
  // The option query is denied: only the reference field leaves the bar.
  const noOpts = bundleFor(t, (f) => (f.cedar.roles.manager.queries = f.cedar.roles.manager.queries.filter((q: string) => q !== 'q.cohorts.list'))).bundle;
  const fields = blocks(docOf(noOpts, ['manager'])).get('filters').props.fields;
  assert.ok(fields.length > 0 && !fields.some((f: any) => typeof f === 'object' && f.query), JSON.stringify(fields));
  // The mutation the security test relies on really keeps an orphan control.
  const kept = blocks(compileScreen(noList, { roles: ['manager'], size: 'large', client: core.clients[0], locale: 'en', route: 'page.learners' }, { unsafeMutation: 'skip_target_binding' }).doc as ScreenDoc);
  assert.ok(kept.has('filters') && !kept.has('list'));
  // A build without the blocks gets the update notice, never a bar that names a missing table.
  const old = compileScreen(bundleFor(t).bundle, { roles: ['manager'], size: 'large', client: core.clients[1], locale: 'en', route: 'page.learners' }).doc as ScreenDoc;
  assert.ok(!['filter-bar@1', 'saved-views@1'].some((x) => [...blocks(old).values()].some((n) => n.block === x)));
});

test('a filter bar drifts red when the blueprint stops filtering a field it offers', () => {
  const t = 'oakridge-tutoring';
  const drifted = structuredClone(core);
  drifted.records.learner.list.filter = drifted.records.learner.list.filter.filter((x: string) => x !== 'level');
  delete drifted.records.learner.operators.level;
  const { bundle } = buildBundle(drifted, structuredClone(bundleFor(t).bundle.files));
  const errs = validateBundle(bundle);
  assert.ok(errs.some((e) => e.code === 'ui.filter.not_filterable' && e.params.field === 'level'), JSON.stringify(errs));
  // A type change in the blueprint (closed list → date) makes the configured operators wrong.
  const retyped = structuredClone(core);
  retyped.records.learner.fields.level = { options: [], type: 'date', nullable: false, ref: null };
  retyped.records.learner.operators.level = ['range', 'relative'];
  const errs2 = validateBundle(buildBundle(retyped, structuredClone(bundleFor(t).bundle.files)).bundle);
  assert.ok(errs2.some((e) => e.code === 'ui.filter.bad_operator' && e.params.field === 'level' && e.params.op === 'in'), JSON.stringify(errs2));
});

test('a filter bar takes a read-model column with the operators the kernel lists for it (G87)', () => {
  const t = 'oakridge-tutoring';
  // `level` served as a read-model column (a computed or a count) rather than a stored field: same operators.
  const computed = structuredClone(core);
  delete computed.records.learner.fields.level;
  computed.records.learner.read.push('level');
  const ok = validateBundle(buildBundle(computed, structuredClone(bundleFor(t).bundle.files)).bundle);
  assert.ok(!ok.some((e) => e.code.startsWith('ui.filter.') && e.params.field === 'level'), JSON.stringify(ok));
  // Without operators (the kernel does not filter it) it is still refused.
  delete computed.records.learner.operators.level;
  const bad = validateBundle(buildBundle(computed, structuredClone(bundleFor(t).bundle.files)).bundle);
  assert.ok(bad.some((e) => e.code === 'ui.filter.not_filterable' && e.params.field === 'level'), JSON.stringify(bad));
});
