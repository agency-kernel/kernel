// k-filter-ui (ADR 039): the filters an agency chose, as the live screen changes serve them, become a filter panel's
// fields: each look on a widget (an unknown look falls back by its operator), shown before "More filters", picked values
// in their order, defaults as the widgets hold them, a locked one held to its default.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { applyOverlay, kindOfServed, mergeLive, servedFields, type LiveOverlay, type ServedFilter } from '@s4/runtime';
import type { EntityMeta } from '@s4/runtime';
import { withLockedFilter, valuesServed, filterOf, held, optionsOf, readsValues, shown, startOf, valuesFilter, withLocked, wireType, fieldOf, type PanelField } from '../../web/src/blocks/filter-panel/logic.ts';

/** Each item as its own block's only filter: a panel takes one filter per field. */
const each = (xs: ServedFilter[]) => xs.map((x) => servedFields([x]).fields[0]);
const item = (x: Partial<ServedFilter> & { field: string; look: string; op: string }): ServedFilter => ({ id: `f_${x.field.replace('.', '_')}`, ...x });

test('SERVED: each look is drawn by the widget that sends its operator; one the panel cannot draw is left out', () => {
  assert.equal(kindOfServed('chips', 'in'), 'chips');
  assert.equal(kindOfServed('list', 'in'), 'chips');
  assert.equal(kindOfServed('list', 'eq'), 'ref');
  assert.equal(kindOfServed('search', 'eq'), 'ref');
  assert.equal(kindOfServed('text', 'contains'), 'text');
  assert.equal(kindOfServed('text', 'eq'), 'text');
  assert.equal(kindOfServed('dates', 'range'), 'date_range');
  assert.equal(kindOfServed('date_shortcuts', 'relative'), 'presets');
  assert.equal(kindOfServed('yes_no', 'eq'), 'yes_no');
  assert.equal(kindOfServed('chips', 'contains_any'), 'chips');
  // a look this renderer does not know: a list of values or text, by its operator
  assert.equal(kindOfServed('slider', 'in'), 'chips', 'SERVED: AN UNKNOWN LOOK FALLS BACK BY ITS OPERATOR');
  assert.equal(kindOfServed('slider', 'contains'), 'text');
  // not drawn yet, or never: left out
  assert.equal(kindOfServed('range', 'range'), null, 'SERVED: A NUMBER RANGE IS LEFT OUT UNTIL DRAWN');
  assert.equal(kindOfServed('chips', 'is_empty'), null);
  assert.equal(kindOfServed('dates', 'relative'), null);
});

test('SERVED: those shown come first, then those under More filters, each in the order served', () => {
  const { fields, more_after } = servedFields([
    item({ field: 'level', look: 'chips', op: 'in', place: 'more' }),
    item({ field: 'status', look: 'chips', op: 'in', label: 'State', values: { pick: ['active', 'paused'] } }),
    item({ field: 'site_id.region', look: 'chips', op: 'in', entity: 'site', values: 'in_use' }),
    item({ field: 'birth_date', look: 'range', op: 'range' }),
    item({ field: 'first_name', look: 'text', op: 'contains', place: 'more', default: 'An', locked: true }),
  ]);
  assert.deepEqual(fields.map((f) => f.field), ['status', 'site_id.region', 'level', 'first_name'], 'SERVED: SHOWN FIRST, THEN MORE, IN ORDER');
  assert.equal(more_after, 2);
  assert.deepEqual(fields[0], { field: 'status', kind: 'chips', label: 'State', options: ['active', 'paused'], served: { id: 'f_status', values: 'pick', op: 'in' } }, 'SERVED: A PICKED SET IS SERVED AS THE OPTIONS');
  assert.deepEqual(fields[1].served, { id: 'f_site_id_region', values: 'in_use', entity: 'site', op: 'in' });
  assert.deepEqual(fields[3], { field: 'first_name', kind: 'text', op: 'contains', default: 'An', locked: true, served: { id: 'f_first_name', values: 'all', op: 'contains' } });
  // all under More filters, or none: no fold
  assert.equal(servedFields([item({ field: 'level', look: 'chips', op: 'in', place: 'more' })]).more_after, undefined);
  assert.deepEqual(servedFields([]).fields, []);
});

const DOC: any = {
  kind: 'screen',
  page: 'page.learners',
  tenant: 't',
  strings: {},
  nav: { items: [], more: [] },
  root: {
    type: 'stack',
    id: 'root',
    children: [
      { type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['list'], fields: [{ field: 'level', kind: 'chips' }], more_after: 1 } },
      { type: 'block', id: 'other', block: 'filter-panel@1', props: { targets: ['list'], fields: [{ field: 'mode', kind: 'chips' }] } },
      { type: 'block', id: 'list', block: 'table@2', props: { query: 'q' } },
    ],
  },
};
const live = (filters: LiveOverlay['filters']): LiveOverlay => ({ version: 1, nodes: [], labels: {}, menu: {}, filters });

test('SERVED: the agency\'s filters replace a panel\'s own; a panel with no entry keeps its own, one with no items shows none', () => {
  const out: any = applyOverlay(DOC, live([{ page: 'page.learners', node: 'panel', items: [item({ field: 'status', look: 'chips', op: 'in' })] }]));
  const [panel, other] = out.root.children;
  assert.deepEqual(panel.props.fields.map((f: any) => f.field), ['status'], 'SERVED: THE AGENCY\'S FILTERS REPLACE THE PANEL\'S');
  assert.equal(panel.props.more_after, undefined, 'the page\'s own fold goes with its fields');
  assert.deepEqual(other.props.fields, [{ field: 'mode', kind: 'chips' }], 'SERVED: A PANEL WITH NO ENTRY KEEPS ITS OWN');
  const none: any = applyOverlay(DOC, live([{ page: 'page.learners', node: 'panel', items: [] }]));
  assert.deepEqual(none.root.children[0].props.fields, [], 'SERVED: NO ITEMS, NO FILTERS');
  // another page's entry changes nothing here
  const elsewhere: any = applyOverlay(DOC, live([{ page: 'page.cohorts', node: 'panel', items: [] }]));
  assert.deepEqual(elsewhere.root.children[0].props.fields, [{ field: 'level', kind: 'chips' }], 'SERVED: ANOTHER PAGE\'S ENTRY CHANGES NOTHING');
  // and a block that is not a filter panel is never given fields
  const table: any = applyOverlay(DOC, live([{ page: 'page.learners', node: 'list', items: [item({ field: 'status', look: 'chips', op: 'in' })] }]));
  assert.equal(table.root.children[2].props.fields, undefined);
});

test('SERVED: the filters of every entity a page reads are kept together', () => {
  const a = live([{ page: 'page.learners', node: 'panel', items: [] }]);
  const b = live([{ page: 'page.learners', node: 'other', items: [] }]);
  assert.deepEqual(mergeLive([a, null, b])?.filters?.map((f) => f.node), ['panel', 'other'], 'SERVED: EVERY ENTITY\'S FILTERS ARE KEPT');
  assert.deepEqual(mergeLive([{ version: 1, nodes: [], labels: {}, menu: {} }])?.filters, []);
});

const META: EntityMeta = {
  entity: 'learner',
  label: 'Learner',
  fields: [
    { name: 'level', type: 'text', nullable: false, required: false, label: 'Level', rules: {}, options: [{ value: 'primary', label: 'Primary' }, { value: 'middle', label: 'Middle' }, { value: 'high', label: 'High' }] },
    { name: 'group_id', type: 'uuid', nullable: true, required: false, label: 'Group', rules: {}, options: [], ref: 'cohort' } as any,
    { name: 'created_at', type: 'timestamp', nullable: false, required: false, label: 'Created', rules: {}, options: [] },
    { name: 'first_name', type: 'text', nullable: false, required: false, label: 'First name', rules: {}, options: [] },
  ],
  states: [],
  list: { operators: { level: ['in'] } },
} as any;
const typeOf = (n: string) => wireType(fieldOf(META, n));

test('SERVED: defaults are what the panel starts with, a locked one held to it', () => {
  const { fields } = servedFields([
    item({ field: 'level', look: 'chips', op: 'in', default: ['middle'], locked: true }),
    item({ field: 'created_at', look: 'date_shortcuts', op: 'relative', default: { span: 'this_month' } }),
    item({ field: 'first_name', look: 'text', op: 'contains', default: 'An' }),
    item({ field: 'group_id', look: 'list', op: 'eq', default: 'g1' }),
    // a default in a shape the filter does not take is left out
    item({ field: 'status', look: 'chips', op: 'in', default: 'active' }),
  ]) as { fields: PanelField[] };
  const start = startOf(fields);
  assert.deepEqual(start, { level: { values: ['middle'] }, created_at: { preset: 'this_month' }, first_name: { value: 'An' }, group_id: { value: 'g1' } }, 'SERVED: DEFAULTS AS THE WIDGETS HOLD THEM');
  assert.deepEqual(filterOf(fields, start, typeOf), {
    and: [
      { field: 'level', op: 'in', values: ['middle'] },
      { field: 'created_at', op: 'relative', span: 'this_month' },
      { field: 'first_name', op: 'contains', value: 'An' },
      { field: 'group_id', op: 'eq', value: 'g1' },
    ],
  });
  // cleared or changed, a locked filter keeps its default; the others go
  const after = withLocked(fields, { level: { values: ['high'] } }, start);
  assert.deepEqual(after, { level: { values: ['middle'] } }, 'SERVED: A LOCKED FILTER KEEPS ITS DEFAULT');
  assert.deepEqual(withLocked(fields, {}, start), { level: { values: ['middle'] } });
  // a locked filter with no default holds nothing to keep
  assert.deepEqual(withLocked([{ field: 'mode', kind: 'chips', locked: true }], {}, {}), {});
});

test('SERVED: a served filter is shown when it fits its field, whatever the pack lists, since the server checked it', () => {
  const [status, created, wrong] = each([
    item({ field: 'first_name', look: 'text', op: 'contains' }),
    item({ field: 'created_at', look: 'dates', op: 'range' }),
    // a look the field does not take: nothing drawn
    item({ field: 'created_at', look: 'chips', op: 'in' }),
  ]) as PanelField[];
  assert.ok(shown(status, META), 'SERVED: A FILTER THE SERVER CHECKED IS SHOWN');
  assert.ok(shown(created, META));
  assert.equal(shown(wrong, META), null);
  // a page's own field still needs the operator in the list's table
  assert.equal(shown({ field: 'first_name', kind: 'text' }, META), null);
});

test('SERVED: choices are read from the server when in use or when the field has no list of its own; a picked set by its values', () => {
  const [inUse, own, ref, pickRef, pickOwn, text] = each([
    item({ field: 'level', look: 'chips', op: 'in', values: 'in_use' }),
    item({ field: 'level', look: 'chips', op: 'in' }),
    item({ field: 'group_id', look: 'list', op: 'eq' }),
    item({ field: 'group_id', look: 'list', op: 'in', values: { pick: ['g2', 'g1'] } }),
    item({ field: 'level', look: 'chips', op: 'in', values: { pick: ['high', 'primary'] } }),
    item({ field: 'first_name', look: 'text', op: 'contains' }),
  ]) as PanelField[];
  const fm = (n: string) => fieldOf(META, n);
  assert.equal(readsValues(inUse, fm('level'), META), true, 'SERVED: VALUES IN USE ARE READ');
  assert.equal(readsValues(own, fm('level'), META), false, 'a field\'s own list needs no read');
  assert.equal(readsValues(ref, fm('group_id'), META), true, 'SERVED: A REFERENCE\'S VALUES ARE READ');
  assert.equal(readsValues(pickOwn, fm('level'), META), false);
  assert.equal(readsValues(text, fm('first_name'), META), false);
  assert.equal(readsValues({ field: 'group_id', kind: 'ref' }, fm('group_id'), META), false, 'a page\'s own field reads its query');
  assert.equal(valuesFilter(pickRef), JSON.stringify({ field: 'group_id', op: 'in', values: ['g2', 'g1'] }), 'SERVED: A PICKED SET IS READ BY ITS VALUES');
  assert.equal(valuesFilter(ref), null);
  // the server's values, in the picked order, worded as the field words its options
  assert.deepEqual(optionsOf(pickRef, fm('group_id')!, META, [], [{ value: 'g1', label: 'Tuesday' }, { value: 'g2', label: 'Thursday' }]), [{ value: 'g2', label: 'Thursday' }, { value: 'g1', label: 'Tuesday' }], 'SERVED: PICKED VALUES IN THEIR ORDER');
  assert.deepEqual(optionsOf(inUse, fm('level')!, META, [], [{ value: 'high', label: 'high' }]), [{ value: 'high', label: 'High' }]);
  assert.deepEqual(optionsOf(pickOwn, fm('level')!, META, []), [{ value: 'high', label: 'High' }, { value: 'primary', label: 'Primary' }]);
});

test('SERVED: a date shortcut offers its default span; picked words of a field the values route cannot read are drawn as they are', () => {
  const [joined, thirty, year] = each([
    item({ field: 'created_at', look: 'date_shortcuts', op: 'relative' }),
    item({ field: 'created_at', look: 'date_shortcuts', op: 'relative', default: { span: 'last_days', n: 30 } }),
    item({ field: 'created_at', look: 'date_shortcuts', op: 'relative', default: { span: 'this_year' } }),
  ]) as PanelField[];
  assert.deepEqual(joined.presets, ['today', 'this_week', 'this_month']);
  assert.deepEqual(thirty.presets, ['today', 'this_week', 'this_month', { span: 'last_days', n: 30 }], 'SERVED: A DEFAULT SPAN JOINS THE BUTTONS');
  assert.deepEqual(year.presets, ['today', 'this_week', 'this_month', 'this_year']);
  assert.deepEqual(startOf([thirty]), { created_at: { preset: 'last_days:30' } }, 'SERVED: A DEFAULT SPAN IS HELD');
  const [words] = servedFields([item({ field: 'group_id.name', look: 'list', op: 'in', entity: 'cohort', values: { pick: ['A', 'B'] } })]).fields as PanelField[];
  const name = { name: 'name', type: 'text', nullable: false, required: false, label: 'Name', rules: {}, options: [] } as any;
  assert.equal(readsValues(words, name, META), false, 'SERVED: A LINKED FIELD IS NOT ASKED OF THE VALUES ROUTE');
  assert.deepEqual(optionsOf(words, name, META, []), [{ value: 'A', label: 'A' }, { value: 'B', label: 'B' }], 'SERVED: PICKED WORDS ARE THE CHOICES');
  assert.deepEqual(held({ values: ['a'] }), ['a']);
  assert.deepEqual(held({ value: 'b' }), ['b']);
  assert.deepEqual(held(undefined), []);
});

test('SERVED: review round 1: a read-model column is not read, a held value is drawn, locked terms join a filter the panel cannot show', () => {
  const meta = { fields: [{ name: 'level', type: 'text' }], read_model: [{ name: 'programme_label', type: 'text' }], status_field: null, states: [] } as any;
  assert.equal(valuesServed('level', meta), true);
  assert.equal(valuesServed('programme_label', meta), false, 'SERVED: A READ-MODEL COLUMN IS NOT READ');
  assert.equal(valuesServed('group_id.name', meta), false);
  const fm = { name: 'level', type: 'text', options: [{ value: 'adult', label: 'Adult' }, { value: 'high', label: 'High school' }] } as any;
  const f = { field: 'level', kind: 'chips', served: { id: 'f', values: 'in_use', op: 'in' } } as PanelField;
  assert.deepEqual(optionsOf(f, fm, meta, [], [{ value: 'high', label: 'high' }], ['adult']), [{ value: 'high', label: 'High school' }, { value: 'adult', label: 'Adult' }], 'SERVED: A HELD VALUE NO ROW HOLDS IS DRAWN');
  const locked = { field: 'mode', op: 'in', values: ['remote'] } as any;
  const outside = { field: 'status', op: 'eq', value: 'active' };
  assert.deepEqual(withLockedFilter(outside, locked), { and: [outside, locked] }, 'SERVED: LOCKED TERMS JOIN AN OUTSIDE FILTER');
  assert.equal(withLockedFilter({ and: [outside, locked] }, locked), null, 'SERVED: LOCKED TERMS ARE PUT IN ONCE');
  assert.deepEqual(withLockedFilter(null, locked), locked);
});
