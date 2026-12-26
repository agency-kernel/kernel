import { test } from 'node:test';
import assert from 'node:assert/strict';
import { z } from 'zod';
import { Navigation, Page, Screens, Tenant, ThemeOverlay } from '@s4/schema';
import { listTenants } from '@s4/compiler';
import { bundleFor, loadBroken } from './helpers.ts';

test('both example tenants validate with zero findings', () => {
  for (const t of listTenants()) {
    const { errors } = bundleFor(t);
    assert.deepEqual(errors, [], `${t}: ${JSON.stringify(errors.slice(0, 5))}`);
  }
});

test('validator rejects every broken config with its reason code', () => {
  const rows = loadBroken();
  assert.ok(rows.length >= 6, 'at least 6 broken configs');
  const table: string[] = [];
  for (const r of rows) {
    const codes = new Set(r.errors.map((e) => e.code));
    for (const want of r.expect) assert.ok(codes.has(want), `${r.file}: expected ${want}, got ${[...codes].join(', ') || 'nothing'}`);
    const hit = r.errors.find((e) => r.expect.includes(e.code))!;
    table.push(`${r.file}\t${r.expect.join('+')}\t${JSON.stringify(hit.params)}`);
    // reason codes are data: a code and string parameters, never a message to parse
    for (const e of r.errors) {
      assert.match(e.code, /^[a-z]+(\.[a-z_]+)+$/);
      for (const v of Object.values(e.params)) assert.equal(typeof v, 'string');
    }
  }
  console.log('BROKEN\n' + table.join('\n'));
});

test('JSON Schema is emitted for every authored file type', () => {
  for (const s of [Page, Navigation, Screens, Tenant, ThemeOverlay]) {
    const js = z.toJSONSchema(s, { unrepresentable: 'any' }) as any;
    assert.ok(js.type === 'object' || js.$ref || js.anyOf, 'schema shape');
  }
});

test('client-time show_if / when is rejected where no renderer evaluates it (no silent drop)', () => {
  const cases: [string, (files: any) => void][] = [
    ['tab', (f) => (findTabs(f.pages['page.team'].layout).tabs[0].show_if = "form.x == 'y'")],
    ['block', (f) => (f.pages['page.me'].layout.children[0].show_if = "row.status == 'late'")],
    ['screen variant', (f) => (f.screens.routes['page.home'].variants[0].when = "form.x == 'y'")],
    ['repeat template', (f) => (findType(f.pages['page.team'].layout, 'repeat').template.show_if = "item.value > 3")],
  ];
  for (const [what, mutate] of cases) {
    const { errors } = bundleFor('northwind-care', mutate);
    assert.ok(errors.some((e) => e.code === 'ui.cel.client_root_not_allowed'), `${what}: ${JSON.stringify(errors.slice(0, 3))}`);
  }
  // allowed where the renderers evaluate it: actions and form fields (the tenants use form.mood already)
  const { errors } = bundleFor('northwind-care', (f) => {
    const t = findType(f.pages['page.team'].layout, 'block', (n: any) => n.props?.row_actions);
    t.props.row_actions[0].show_if = "row.carer != ''";
  });
  assert.deepEqual(errors, []);
});

test('unknown props are rejected (deny by default): a block cannot carry a reference the schema does not declare', () => {
  const { errors } = bundleFor('northwind-care', (f) => {
    findType(f.pages['page.team'].layout, 'block', (n: any) => n.props?.row_actions).props.secret = { command: 'invoice.send' };
  });
  assert.ok(errors.some((e) => e.code === 'ui.schema.invalid' && /secret/.test(e.params.message + e.params.path)), JSON.stringify(errors));
});

function findType(n: any, type: string, pred: (n: any) => boolean = () => true): any {
  if (!n || typeof n !== 'object') return null;
  if (n.type === type && pred(n)) return n;
  for (const v of Object.values(n)) {
    const kids = Array.isArray(v) ? v : [v];
    for (const k of kids) {
      const r = findType(k, type, pred);
      if (r) return r;
    }
  }
  return null;
}
const findTabs = (n: any) => findType(n, 'tabs');

test('records queries are checked against the pack blueprint list contract (no drift from the server)', async () => {
  const { buildBundle, validateBundle } = await import('@s4/compiler');
  const { core, bundleFor } = await import('./helpers.ts');
  const records = listTenants().filter((t) => bundleFor(t).bundle.files.tenant.api === 'records');
  assert.ok(records.length >= 2, 'records tenants');
  for (const t of records) {
    const codes = (m: (files: any) => void) => new Set(bundleFor(t, m).errors.map((e) => `${e.code}:${e.params.field ?? e.params.entity}`));
    const [qid, q] = Object.entries<any>(bundleFor(t).bundle.files.tenant.queries).find(([, q]) => q.kind === 'list' && core.records[q.entity]?.served)!;
    const c = core.records[q.entity];
    const notFilter = Object.keys(c.fields).find((f) => !c.list.filter.includes(f))!;
    const notSort = Object.keys(c.fields).find((f) => !c.list.sort.includes(f))!;
    assert.ok(codes((f) => f.tenant.queries[qid].fields.push('no_such_field')).has('ui.query.unknown_field:no_such_field'), t);
    assert.ok(codes((f) => (f.tenant.queries[qid].args = { [`f.${notFilter}`]: 'x' })).has(`ui.query.not_filterable:${notFilter}`), t);
    assert.ok(codes((f) => (f.tenant.queries[qid].args = { sort: `-${notSort}` })).has(`ui.query.not_sortable:${notSort}`), t);
    assert.ok(codes((f) => (f.tenant.queries[qid].args = { by: notFilter })).has(`ui.query.not_filterable:${notFilter}`), t);
    assert.ok(codes((f) => (f.tenant.queries[qid].entity = 'no_such_entity')).has('ui.query.entity_not_served:no_such_entity'), t);
    // Drift: the blueprint stops accepting a filter the tenant uses → the tenant turns red at validation.
    const used = Object.values<any>(bundleFor(t).bundle.files.tenant.queries).flatMap((x) => Object.keys(x.args ?? {}).filter((k) => k.startsWith('f.')).map((k) => k.slice(2)));
    if (used.length) {
      const drifted = structuredClone(core);
      const dc = drifted.records[q.entity];
      dc.list.filter = dc.list.filter.filter((x: string) => x !== used[0]);
      const { bundle } = buildBundle(drifted, structuredClone(bundleFor(t).bundle.files));
      assert.ok(validateBundle(bundle).some((e) => e.code === 'ui.query.not_filterable' && e.params.field === used[0]), `${t}: drift on ${used[0]}`);
    }
  }
});

test('reference fields of records forms use the generic ref-picker, checked against the blueprints', async () => {
  const { buildBundle, validateBundle } = await import('@s4/compiler');
  const { core, bundleFor } = await import('./helpers.ts');
  const records = listTenants().filter((t) => bundleFor(t).bundle.files.tenant.api === 'records');
  let checked = 0;
  for (const t of records) {
    // The first records form with a picker, found in the authored pages.
    const findForm = (files: any): any => {
      let hit: any = null;
      const visit = (x: any) => {
        if (hit || !x || typeof x !== 'object') return;
        if (Array.isArray(x)) return x.forEach(visit);
        if (x.type === 'block' && x.props?.layout?.some((g: any) => g.fields.some((fl: any) => fl?.picker))) hit = x;
        Object.values(x).forEach(visit);
      };
      visit(files.pages);
      return hit;
    };
    const form = findForm(bundleFor(t).bundle.files);
    assert.ok(form, `${t}: a form with a picker`);
    const pickerOf = (files: any) => findForm(files).props.layout.flatMap((g: any) => g.fields).find((fl: any) => fl?.picker);
    const errs = (m: (files: any) => void) => bundleFor(t, m).errors;
    const has = (m: (files: any) => void, code: string, field?: string) =>
      assert.ok(errs(m).some((e) => e.code === code && (field === undefined || e.params.field === field)), `${t}: expected ${code} ${field ?? ''}: ${JSON.stringify(errs(m))}`);
    assert.deepEqual(errs(() => {}), [], `${t} is clean`);
    // A ref field without the picker, a picker on a field that is no ref, a picker searching another entity.
    has((f) => delete pickerOf(f).picker, 'ui.form.ref_needs_picker', pickerOf(bundleFor(t).bundle.files).field);
    has((f) => {
      const g = findForm(f).props.layout[0];
      g.fields = g.fields.map((fl: any) => (fl === 'level' ? { field: 'level', picker: { query: pickerOf(f).picker.query } } : fl));
      if (!g.fields.some((fl: any) => fl?.field === 'level')) g.fields.push({ field: 'level', picker: { query: pickerOf(f).picker.query } });
    }, 'ui.form.picker_not_a_ref', 'level');
    has((f) => (pickerOf(f).picker.query = 'q.cohorts.list'), 'ui.form.picker_wrong_query');
    // G79: `multiple` only on a list of references (`refs`); a single reference is picked one at a time.
    has((f) => (pickerOf(f).picker.multiple = true), 'ui.form.picker_multiple', pickerOf(bundleFor(t).bundle.files).field);
    // The picker query must read what the target's display shows.
    const pq = pickerOf(bundleFor(t).bundle.files).picker.query;
    has((f) => (f.tenant.queries[pq].fields = ['id']), 'ui.form.picker_missing_field', 'name');
    // adding from the picker: a create of the field's target, into a text field that create takes
    has((f) => (pickerOf(f).picker.create = { command: 'learner.update', field: 'name' }), 'ui.form.picker_bad_create', pickerOf(bundleFor(t).bundle.files).field);
    // … each of the three alone, and only one at a time: a list picker offers no adding
    const own = pickerOf(bundleFor(t).bundle.files);
    const target = bundleFor(t).bundle.files.tenant.queries[own.picker.query].entity;
    const tc = core.records![target];
    const text = tc.create!.find((n) => tc.fields[n].type === 'text')!;
    const other = tc.create!.find((n) => tc.fields[n].type !== 'text')!;
    assert.ok(text && other, `${t}: ${target} has the fields these cases need`);
    const adds = (field: string) => (f: any) => (pickerOf(f).picker.create = { command: `${target}.create`, field });
    assert.ok(!errs(adds(text)).some((e) => e.code === 'ui.form.picker_bad_create'), `${t}: ${text} may be added`);
    has(adds(other), 'ui.form.picker_bad_create', own.field);
    const shut = structuredClone(core);
    shut.records![target].create = tc.create!.filter((n) => n !== text);
    const files = structuredClone(bundleFor(t).bundle.files);
    adds(text)(files);
    assert.ok(validateBundle(buildBundle(shut, files).bundle).some((e) => e.code === 'ui.form.picker_bad_create'), `${t}: a create does not take ${text}`);
    has((f) => (adds(text)(f), (pickerOf(f).picker.multiple = true)), 'ui.form.picker_bad_create', own.field);
    // A create form sets only the blueprint's create.fields (the group goes through its command).
    has((f) => findForm(f).props.layout[0].fields.push('group_id'), 'ui.form.field_not_writable', 'group_id');
    // Pickers search on interaction: they do not count against the page-load query budget, but against their own.
    assert.ok(!errs(() => {}).some((e) => e.code === 'ui.limit.queries'), t);
    // G-PCC-LAZY-PICKERS: seven pickers on seven different queries exceed it (one query several pickers name counts once)
    has((f) => {
      const p = pickerOf(f);
      const q = p.picker.query;
      const names = Array.from({ length: 7 }, (_, i) => `${q}_${i}`);
      for (const n of names) f.tenant.queries[n] = structuredClone(f.tenant.queries[q]);
      findForm(f).props.layout.push({ fields: names.map((n) => ({ ...p, picker: { ...p.picker, query: n } })) });
    }, 'ui.limit.lazy_queries');
    // Drift: the target stops being searchable → the tenant turns red.
    const targetEntity: string = bundleFor(t).bundle.files.tenant.queries[pq].entity;
    assert.ok(core.records[targetEntity].list.search.length, 'target searchable');
    const drifted = structuredClone(core);
    drifted.records[targetEntity].list.search = [];
    const { bundle } = buildBundle(drifted, structuredClone(bundleFor(t).bundle.files));
    assert.ok(validateBundle(bundle).some((e) => e.code === 'ui.query.no_search'), `${t}: drift`);
    checked++;
  }
  assert.ok(checked >= 2, 'both records tenants');
});

test('a command form may lay out exactly what its command takes', () => {
  const patch = (fields: unknown[]) => (files: any) => {
    const p = files.pages['page.learners'];
    p.patch = [...(p.patch ?? []), { set: { node: 'edit_form', 'props.command': 'learner.assign_group', 'props.layout': [{ fields }] } }];
  };
  const formErrors = (fields: unknown[]) => bundleFor('oakridge-tutoring', patch(fields)).errors.filter((e) => e.code.startsWith('ui.form.') || e.code === 'ui.ref.unknown_field');
  assert.deepEqual(formErrors([{ field: 'group_id', picker: { query: 'q.cohorts.list' } }]), []);
  assert.deepEqual(formErrors(['first_name']).map((e) => e.code), ['ui.form.field_not_writable']);
  assert.deepEqual(formErrors(['no_such_input']).map((e) => e.code), ['ui.ref.unknown_field']);
});

test('a records form takes values from the route or its record: each a field its command writes, each a read the page or record can serve (f0a #11)', async () => {
  const { compileScreen } = await import('@s4/compiler');
  const { core, bundleFor } = await import('./helpers.ts');
  // the edit form runs learner.assign_group (writes group_id) on its record q.learner.one; the page declares `group`
  const patch = (values: Record<string, string>, o: { record?: boolean; params?: boolean } = {}) => (files: any) => {
    const p = files.pages['page.learners'];
    if (o.params !== false) p.params = { group: { type: 'uuid' } };
    const set: any = { 'props.command': 'learner.assign_group', 'props.layout': [{ fields: [{ field: 'group_id', picker: { query: 'q.cohorts.list' } }] }], 'props.values': values };
    if (o.record === false) set['props.record'] = undefined;
    p.patch = [...(p.patch ?? []), { set: { node: 'edit_form', ...set } }];
    if (o.record === false) files.pages['page.learners'].patch.push({ set: { node: 'edit_form', 'props.mode': 'create' } });
  };
  const codes = (e: any) => e.code.startsWith('ui.form.') || e.code.startsWith('ui.ref.') || e.code.startsWith('ui.schema.');
  const errs = (values: Record<string, string>, o?: { record?: boolean; params?: boolean }) => bundleFor('oakridge-tutoring', patch(values, o)).errors.filter(codes);
  const brief = (e: any[]) => e.map((x) => [x.code, x.params.field, x.params.param].filter(Boolean));
  assert.deepEqual(errs({ group_id: 'params.group' }), [], 'the schema takes values: a declared route parameter');
  assert.deepEqual(errs({ group_id: 'row.group_id' }), [], 'a field the record query returns');
  assert.deepEqual(errs({ group_id: "'g1'" }), [], 'a quoted literal');
  assert.deepEqual(brief(errs({ group_id: 'params.nope' })), [['ui.form.value_unknown_param', 'group_id', 'nope']], 'a route parameter the page does not declare');
  assert.deepEqual(brief(errs({ group_id: 'params.group' }, { params: false })), [['ui.form.value_unknown_param', 'group_id', 'group']], 'a page with no parameters');
  assert.deepEqual(brief(errs({ group_id: 'row.no_such' })), [['ui.ref.unknown_field', 'row.no_such']], 'a field the record query does not return');
  assert.ok(brief(errs({ group_id: 'row.group_id' }, { record: false })).some((e) => e[0] === 'ui.form.value_no_row'), 'a row value on a form with no record to read it from');
  assert.deepEqual(brief(errs({ first_name: "'x'" })), [['ui.form.field_not_writable', 'first_name']], 'a field the command does not write');
  assert.deepEqual(brief(errs({ no_such_field: "'x'" })), [['ui.ref.unknown_field', 'no_such_field']], 'a key that is no field of the form');
  for (const bad of ['params.(', 'principal.id', 'params.a.b', '42'])
    assert.ok(errs({ group_id: bad }).some((e) => e.code === 'ui.schema.invalid'), `a value is a binding: ${bad}`);
  // compiled: the form goes with its values to whom it may serve, and is not sent when a value cannot be read
  const formOf = (values: Record<string, string>, o?: { params?: boolean }) => {
    const { bundle } = bundleFor('oakridge-tutoring', patch(values, o));
    const found: any[] = [];
    for (const r of bundle.files.tenant.roles as string[]) {
      const d: any = compileScreen(bundle, { roles: [r], size: 'large', client: core.clients[0], locale: 'en', route: 'page.learners' }).doc;
      const visit = (x: any): void => {
        if (!x || typeof x !== 'object') return;
        if (Array.isArray(x)) return x.forEach(visit);
        if (x.id === 'edit_form' && x.props) found.push(x.props);
        Object.values(x).forEach(visit);
      };
      visit(d.root);
    }
    return found;
  };
  const ok = formOf({ group_id: 'row.group_id' });
  assert.ok(ok.length > 0 && ok.every((p) => p.values.group_id === 'row.group_id'), 'some role gets the form with its values');
  assert.ok(formOf({ group_id: 'params.group' }).length > 0, 'a declared parameter is served');
  assert.deepEqual(formOf({ group_id: 'row.no_such' }), [], 'a record field the query does not return: no form, for anyone');
  assert.deepEqual(formOf({ group_id: 'params.group' }, { params: false }), [], 'a parameter the page does not declare: no form, for anyone');
});
