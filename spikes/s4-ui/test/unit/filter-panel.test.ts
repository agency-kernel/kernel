// filter-panel@1 (block B1): each widget kind emits one operator of the records API's filter vocabulary
// (docs/filters.md), the panel's state round-trips through the wire form, a widget shows only where the server serves
// its operator, and the compiler binds the panel to its targets like the filter bar (no target the reader may see:
// no panel; a denied option query: no field).
process.env.TZ = 'Europe/Paris';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, validateBundle, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, FILTER_PANEL_MAX_FIELDS, type ScreenDoc } from '@s4/schema';
import type { EntityMeta } from '@s4/runtime';
import { assign, filterOf, optionsOf, presetsOf, shown, splitMore, stateOf, termOf, wireType, type PanelField } from '../../web/src/blocks/filter-panel/logic.ts';
import { bundleFor, core } from './helpers.ts';

const F: PanelField[] = [
  { field: 'level', kind: 'chips' },
  { field: 'born', kind: 'date_range' },
  { field: 'created', kind: 'date_range' },
  { field: 'created', kind: 'presets', presets: ['today', { span: 'last_days', n: 7 }] },
  { field: 'group_ref', kind: 'ref', query: 'q.groups' },
  { field: 'active_flag', kind: 'yes_no' },
  { field: 'n', kind: 'chips' },
];
const TYPES: Record<string, string> = { level: 'text', born: 'date', created: 'timestamp', group_ref: 'uuid', active_flag: 'bool', n: 'int' };
const typeOf = (f: string) => TYPES[f] ?? 'text';

test('each kind emits its one operator, typed by the field; empty widgets add nothing', () => {
  assert.deepEqual(termOf(F[0], { values: ['a', 'b'] }, 'text'), { field: 'level', op: 'in', values: ['a', 'b'] });
  assert.deepEqual(termOf(F[6], { values: ['3'] }, 'int'), { field: 'n', op: 'in', values: [3] });
  assert.equal(termOf(F[0], { values: [] }, 'text'), null);
  // a date range is inclusive on screen, `to` exclusive on the wire (the day after)
  assert.deepEqual(termOf(F[1], { from: '2026-03-01', to: '2026-03-31' }, 'date'), { field: 'born', op: 'range', from: '2026-03-01', to: '2026-04-01' });
  assert.deepEqual(termOf(F[1], { to: '2026-12-31' }, 'date'), { field: 'born', op: 'range', to: '2027-01-01' });
  assert.equal(termOf(F[1], { from: 'not a day' }, 'date'), null);
  // timestamps: local midnights (Paris), across the March daylight-saving change
  assert.deepEqual(termOf(F[2], { from: '2026-03-28', to: '2026-03-29' }, 'timestamp'), { field: 'created', op: 'range', from: '2026-03-27T23:00:00.000Z', to: '2026-03-29T22:00:00.000Z' });
  assert.deepEqual(termOf(F[3], { preset: 'today' }, 'timestamp'), { field: 'created', op: 'relative', span: 'today' });
  assert.deepEqual(termOf(F[3], { preset: 'last_days:7' }, 'timestamp'), { field: 'created', op: 'relative', span: 'last_days', n: 7 });
  assert.equal(termOf(F[3], { preset: '' }, 'timestamp'), null);
  assert.deepEqual(termOf(F[4], { value: 'u1' }, 'uuid'), { field: 'group_ref', op: 'eq', value: 'u1' });
  assert.deepEqual(termOf(F[5], { value: 'false' }, 'bool'), { field: 'active_flag', op: 'eq', value: false });
  assert.equal(termOf(F[5], { value: '' }, 'bool'), null, 'Any is no term');
  assert.equal(termOf({ field: 'x', kind: 'teleport' }, { value: 'y' }, 'text'), null, 'an unknown kind emits nothing');
});

test('the panel is an AND of its widgets, and a filter it wrote comes back into the same widgets', () => {
  const state = { level: { values: ['a'] }, born: { from: '2026-01-01', to: '2026-01-31' }, created: { preset: 'last_days:7' }, group_ref: { value: 'u1' }, active_flag: { value: 'true' } };
  const f = filterOf(F, state, typeOf) as any;
  assert.equal(f.and.length, 5);
  assert.deepEqual(stateOf(F, f), state);
  assert.deepEqual(filterOf(F, stateOf(F, JSON.parse(JSON.stringify(f)))!, typeOf), f);
  assert.equal(filterOf(F, {}, typeOf), null);
  assert.deepEqual(stateOf(F, null), {});
  // a timestamp range comes back to the days the inputs showed
  const ts = filterOf(F, { created: { from: '2026-03-28', to: '2026-03-29' } }, typeOf);
  assert.deepEqual(stateOf([F[2]], ts), { created: { from: '2026-03-28', to: '2026-03-29' } });
});

test('a filter the panel cannot show is reported (null), never half shown', () => {
  assert.equal(stateOf(F, { or: [{ field: 'level', op: 'in', values: ['a'] }] }), null, 'OR groups');
  assert.equal(stateOf(F, { field: 'level', op: 'not_in', values: ['a'] }), null, 'another operator');
  assert.equal(stateOf(F, { field: 'notes', op: 'eq', value: 'x' }), null, 'a field the panel does not offer');
  assert.equal(stateOf(F, { and: [{ field: 'level', op: 'in', values: ['a'] }, { field: 'level', op: 'in', values: ['b'] }] }), null, 'the same widget twice');
  assert.equal(stateOf(F, { field: 'created', op: 'relative', span: 'this_month' }), null, 'a preset the field does not offer');
  assert.equal(stateOf(F, { field: 'active_flag', op: 'eq', value: 'yes' }), null, 'a yes/no that is not a boolean');
  assert.equal(stateOf(F, 'garbage'), null);
});

test('a widget shows only for a known kind on a fitting field whose operator the server serves', () => {
  const meta = {
    entity: 'e',
    label: 'E',
    states: [],
    commands: {},
    fields: Object.entries(TYPES).map(([name, type]) => ({ name, type, label: name, nullable: true, required: false, rules: {}, options: [] })),
    list: { search: [], filter: [], sort: [], operators: { level: ['eq', 'in', 'not_in'], born: ['range', 'relative'], created: ['range', 'relative'], group_ref: ['eq', 'in'], active_flag: ['eq'] }, spans: ['today', 'this_week', 'last_days'] },
  } as unknown as EntityMeta;
  assert.deepEqual(
    F.map((f) => !!shown(f, meta)),
    [true, true, true, true, true, true, false],
    'n serves no operator',
  );
  assert.equal(shown({ field: 'level', kind: 'yes_no' }, meta), null, 'yes/no on text');
  assert.equal(shown({ field: 'born', kind: 'chips' }, meta), null, 'chips on a date');
  assert.equal(shown({ field: 'level', kind: 'teleport' }, meta), null, 'unknown kind');
  assert.equal(shown({ field: 'level', kind: 'chips' }, null), null, 'no meta yet');
  assert.deepEqual(presetsOf({ field: 'created', kind: 'presets' }, meta), ['today', 'this_week'], 'defaults narrowed to served spans');
  assert.deepEqual(presetsOf(F[3], meta), ['today', { span: 'last_days', n: 7 }]);
});

// G76: "has a related record" is a yes/no over a reference: yes keeps rows that hold one, no rows that hold none.
test('a yes/no over a reference filters on presence, round-trips, and shows only where both operators are served', () => {
  const has: PanelField = { field: 'group_ref', kind: 'yes_no', label: 'Has a group' };
  assert.deepEqual(termOf(has, { present: 'false' }, 'ref'), { field: 'group_ref', op: 'is_empty' });
  assert.equal(termOf(has, { present: '' }, 'ref'), null, 'Any is no term');
  // a boolean keeps its `eq`
  assert.deepEqual(termOf(F[5], { value: 'true' }, 'bool'), { field: 'active_flag', op: 'eq', value: true });
  const fields = [F[0], has];
  assert.deepEqual(termOf(has, { present: 'true' }, 'ref'), { field: 'group_ref', op: 'is_not_empty' });
  assert.equal(termOf(has, { value: 'true' }, 'ref'), null, 'a picker value on the same field is not a presence answer');
  for (const v of ['true', 'false']) {
    const state = { level: { values: ['a'] }, group_ref: { present: v } };
    const f = filterOf(fields, state, (x) => (x === 'group_ref' ? 'ref' : 'text'));
    assert.deepEqual(stateOf(fields, JSON.parse(JSON.stringify(f))), state);
  }
  assert.equal(stateOf([has], { field: 'group_ref', op: 'is_empty', value: 'x' }), null, 'a presence term with a value');
  // a picker and a "has one" on the same reference keep their own answers, both ways
  const both = [F[4], has];
  const s2 = { group_ref: { value: 'u1', present: 'true' } };
  const f2 = filterOf(both, s2, () => 'ref');
  assert.deepEqual(f2, { and: [{ field: 'group_ref', op: 'eq', value: 'u1' }, { field: 'group_ref', op: 'is_not_empty' }] });
  assert.deepEqual(stateOf(both, f2), s2);
  assert.deepEqual(stateOf(both, { and: [{ field: 'group_ref', op: 'is_empty' }, { field: 'group_ref', op: 'eq', value: 'u1' }] }), { group_ref: { present: 'false', value: 'u1' } });
  assert.equal(stateOf(both, { and: [{ field: 'group_ref', op: 'is_empty' }, { field: 'group_ref', op: 'is_not_empty' }] }), null, 'the same widget twice');
  assert.deepEqual(assign({ present: 'true', value: 'u1' }, { value: 'u2' }), { value: 'u2', present: 'true' }, 'picking keeps the presence answer');
  assert.deepEqual(assign({ present: 'true' }, { present: '' }), { present: '' });
  assert.deepEqual(assign({ from: '2026-01-01' }, { preset: 'today' }), { preset: 'today' }, 'other widgets still replace each other');
  assert.equal(stateOf([has], { field: 'group_ref', op: 'eq', value: 'u1' }), null, 'an eq on a reference is not a yes/no');
  const metaWith = (ops: string[]) =>
    ({
      entity: 'e',
      label: 'E',
      states: [],
      commands: {},
      fields: [{ name: 'group_ref', type: 'uuid', ref: 'group', label: 'Group', nullable: true, required: false, rules: {}, options: [] }],
      list: { search: [], filter: [], sort: [], operators: { group_ref: ops } },
    }) as unknown as EntityMeta;
  assert.ok(shown(has, metaWith(['eq', 'in', 'not_in', 'is_empty', 'is_not_empty'])));
  assert.equal(shown(has, metaWith(['eq', 'in', 'not_in', 'is_not_empty'])), null, 'no is_empty served');
  assert.equal(shown(has, metaWith(['eq', 'in', 'not_in'])), null, 'a required reference serves no presence');
  assert.equal(wireType(metaWith([]).fields[0]), 'ref');
  assert.equal(wireType({ type: 'uuid', ref: null }), 'uuid', 'a plain uuid is not a reference');
  assert.equal(shown({ field: 'n', kind: 'yes_no' }, { ...metaWith([]), fields: [{ name: 'n', type: 'int', label: 'N', nullable: true, required: false, rules: {}, options: [] }], list: { search: [], filter: [], sort: [], operators: { n: ['eq', 'is_empty', 'is_not_empty'] } } } as any), null, 'yes/no on a number');
});

test('more_after folds the fields from that index behind "More filters"; absent or invalid keeps them all', () => {
  const xs = [1, 2, 3, 4, 5];
  assert.deepEqual(splitMore(xs, 3), { main: [1, 2, 3], more: [4, 5] });
  assert.deepEqual(splitMore(xs, undefined), { main: xs, more: [] }, 'default: today\'s panel');
  assert.deepEqual(splitMore(xs, 5), { main: xs, more: [] });
  assert.deepEqual(splitMore(xs, 9), { main: xs, more: [] });
  for (const bad of [0, -1, 2.5, '2', null]) assert.deepEqual(splitMore(xs, bad), { main: xs, more: [] }, String(bad));
});

test('G-PCA-16 the panel schema takes more_after, a whole index from 1 to the field cap', () => {
  const props = (more_after: unknown) => ({ targets: ['list'], fields: [{ field: 'a', kind: 'text' }, { field: 'b', kind: 'chips' }], more_after });
  assert.ok(BLOCK_PROPS['filter-panel@1'].safeParse(props(1)).success, 'PCA-16: MORE_AFTER ACCEPTED');
  for (const bad of [0, 2.5, '1', FILTER_PANEL_MAX_FIELDS + 1]) assert.ok(!BLOCK_PROPS['filter-panel@1'].safeParse(props(bad)).success, `refused: ${String(bad)}`);
});

test('limits: a panel offers up to 20 fields, and a table up to 20 list filters', () => {
  const field = (i: number) => ({ field: `f${i}`, kind: 'chips' });
  const panel = (n: number) => ({ targets: ['list'], fields: Array.from({ length: n }, (_, i) => field(i)) });
  assert.equal(FILTER_PANEL_MAX_FIELDS, 20);
  assert.ok(BLOCK_PROPS['filter-panel@1'].safeParse(panel(20)).success);
  assert.ok(!BLOCK_PROPS['filter-panel@1'].safeParse(panel(21)).success);
  assert.ok(!BLOCK_PROPS['filter-panel@1'].safeParse({ targets: ['list'], fields: [{ field: 'a', kind: 'teleport' }] }).success, 'an unknown kind is refused at build');
  const table = (n: number) => ({ query: 'q.list', columns: ['a'], filters: Array.from({ length: n }, (_, i) => ({ field: `f${i}` })) });
  assert.ok(BLOCK_PROPS['table@2'].safeParse(table(20)).success);
  assert.ok(!BLOCK_PROPS['table@2'].safeParse(table(21)).success);
});

const PANEL = {
  type: 'block',
  id: 'panel',
  block: 'filter-panel@1',
  props: {
    targets: ['list'],
    fields: [
      { field: 'level', kind: 'chips' },
      { field: 'birth_date', kind: 'date_range' },
      { field: 'created_at', kind: 'presets' },
      { field: 'group_id', kind: 'ref', query: 'q.cohorts.list', value: 'id', option_label: 'name' },
    ],
  },
};
const withPanel = (f: any) => f.pages['page.learners'].layout.children.unshift(structuredClone(PANEL));
const docOf = (b: any, roles: string[], client = core.clients[0]) => compileScreen(b, { roles, size: 'large', client, locale: 'en', route: 'page.learners' }).doc as ScreenDoc;
const blocks = (doc: ScreenDoc) => {
  const out = new Map<string, any>();
  walkDoc(doc.root, (n) => n.type === 'block' && out.set(n.id, n));
  return out;
};

test('the panel is validated, sent with a target the reader may read, and a denied option query drops its field', () => {
  const t = 'oakridge-tutoring';
  const ok = bundleFor(t, withPanel);
  assert.deepEqual(ok.errors, []);
  const b = blocks(docOf(ok.bundle, ['manager'])).get('panel');
  assert.deepEqual(b?.props.targets, ['list']);
  assert.equal(b.props.fields.length, 4);
  const noList = bundleFor(t, (f) => (withPanel(f), (f.cedar.roles.manager.queries = f.cedar.roles.manager.queries.filter((q: string) => q !== 'q.learners.list')))).bundle;
  assert.ok(!blocks(docOf(noList, ['manager'])).has('panel'), 'no readable target: no panel');
  const noOpts = bundleFor(t, (f) => (withPanel(f), (f.cedar.roles.manager.queries = f.cedar.roles.manager.queries.filter((q: string) => q !== 'q.cohorts.list')))).bundle;
  const fields = blocks(docOf(noOpts, ['manager'])).get('panel').props.fields;
  assert.deepEqual(
    fields.map((f: any) => f.field),
    ['level', 'birth_date', 'created_at'],
  );
  // the validator applies the filter contract: a field the list does not filter on is refused
  const bad = bundleFor(t, (f) => (withPanel(f), f.pages['page.learners'].layout.children[0].props.fields.push({ field: 'notes', kind: 'chips' })));
  assert.ok(bad.errors.some((e) => e.code === 'ui.filter.not_filterable' && e.params.field === 'notes'), JSON.stringify(bad.errors));
  // an older app without the block gets no panel (the update notice instead)
  assert.ok(![...blocks(docOf(ok.bundle, ['manager'], core.clients.find((c) => c.id === 'native-1.0')!)).values()].some((n) => n.block === 'filter-panel@1'));
  assert.deepEqual(validateBundle(ok.bundle), []);
});

// G-PCA-17: a `text` widget sends the typed text with `contains` (or `eq` when configured), round-trips, and shows only
// where the server serves that operator on a plain field.
test('a text widget sends contains (or its configured eq), round-trips, and shows only where that operator is served', () => {
  const name: PanelField = { field: 'last_name', kind: 'text' };
  const code: PanelField = { field: 'code', kind: 'text', op: 'eq' };
  assert.deepEqual(termOf(name, { value: '  Mart ' }, 'text'), { field: 'last_name', op: 'contains', value: 'Mart' });
  assert.equal(termOf(name, { value: '   ' }, 'text'), null, 'blank text is no term');
  assert.equal(termOf(name, {}, 'text'), null);
  assert.deepEqual(termOf(code, { value: 'AB-12' }, 'text'), { field: 'code', op: 'eq', value: 'AB-12' }, 'G-PCA-17: A TEXT WIDGET WITH OP EQ SENDS EQ');
  const fields = [F[0], name, code];
  const state = { level: { values: ['a'] }, last_name: { value: 'Mart' }, code: { value: 'AB-12' } };
  const f = filterOf(fields, state, () => 'text');
  assert.deepEqual(stateOf(fields, JSON.parse(JSON.stringify(f))), state);
  assert.equal(stateOf([name], { field: 'last_name', op: 'eq', value: 'Mart' }), null, 'G-PCA-17: AN EQ IS NOT READ BACK INTO A CONTAINS WIDGET');
  assert.equal(stateOf([code], { field: 'code', op: 'contains', value: 'AB' }), null, 'a contains is not an eq widget');
  assert.equal(stateOf([name], { field: 'last_name', op: 'contains', value: '' }), null, 'an empty text term');
  const meta = {
    entity: 'e',
    label: 'E',
    states: [],
    commands: {},
    fields: [
      { name: 'last_name', type: 'text', label: 'Last name', nullable: true, required: false, rules: {}, options: [] },
      { name: 'code', type: 'text', label: 'Code', nullable: true, required: false, rules: {}, options: [] },
      { name: 'born', type: 'date', label: 'Born', nullable: true, required: false, rules: {}, options: [] },
      { name: 'group_ref', type: 'uuid', ref: 'group', label: 'Group', nullable: true, required: false, rules: {}, options: [] },
    ],
    list: { search: [], filter: [], sort: [], operators: { last_name: ['contains'], code: ['contains'], born: ['contains', 'range'], group_ref: ['eq', 'contains'] } },
  } as unknown as EntityMeta;
  assert.ok(shown(name, meta));
  assert.equal(shown(code, meta), null, 'eq is not served on code');
  assert.ok(shown(code, { ...meta, list: { ...meta.list, operators: { code: ['eq', 'contains'] } } } as any));
  assert.equal(shown({ field: 'last_name', kind: 'text' }, { ...meta, list: { ...meta.list, operators: { last_name: ['eq'] } } } as any), null, 'contains not served');
  assert.equal(shown({ field: 'born', kind: 'text' }, meta), null, 'text on a date');
  assert.equal(shown({ field: 'group_ref', kind: 'text' }, meta), null, 'text on a reference');
});

test('a text field is checked at build: its op is contains or eq, only text takes one, and the target must serve it', () => {
  const props = (fl: any) => ({ targets: ['list'], fields: [fl] });
  const P = BLOCK_PROPS['filter-panel@1'];
  assert.ok(P.safeParse(props({ field: 'last_name', kind: 'text' })).success);
  assert.ok(P.safeParse(props({ field: 'last_name', kind: 'text', op: 'eq' })).success);
  assert.ok(!P.safeParse(props({ field: 'last_name', kind: 'text', op: 'starts_with' })).success, 'an unknown op');
  const t = 'oakridge-tutoring';
  const add = (fl: any) => (f: any) => (withPanel(f), f.pages['page.learners'].layout.children[0].props.fields.push(fl));
  assert.deepEqual(bundleFor(t, add({ field: 'last_name', kind: 'text' })).errors, []);
  const eq = bundleFor(t, add({ field: 'last_name', kind: 'text', op: 'eq' })).errors;
  assert.ok(eq.some((e) => e.code === 'ui.filter.bad_operator' && e.params.field === 'last_name' && e.params.op === 'eq'), JSON.stringify(eq));
  const level = bundleFor(t, add({ field: 'level', kind: 'text' })).errors;
  assert.ok(level.some((e) => e.code === 'ui.filter.not_searchable' && e.params.field === 'level'), JSON.stringify(level));
  const chipsOp = bundleFor(t, add({ field: 'level', kind: 'chips', op: 'eq' })).errors;
  assert.ok(chipsOp.some((e) => e.code === 'ui.filter.op_without_text' && e.params.field === 'level'), `G-PCA-17: AN OP ON A NON-TEXT WIDGET IS REFUSED ${JSON.stringify(chipsOp)}`);
});

test('chips `options`: only the values listed, in their order, out of the states or the closed list; refused on another kind', () => {
  const states = [
    { value: 'planned', label: 'Planned' },
    { value: 'in_progress', label: 'In progress' },
    { value: 'done', label: 'Done' },
    { value: 'archived', label: 'Archived' },
  ];
  const meta = { entity: 'occurrence', label: 'Session', fields: [], states, status_field: 'status', commands: {} } as any;
  const fm = { name: 'status', type: 'text' } as any;
  assert.deepEqual(optionsOf({ field: 'status', kind: 'chips' }, fm, meta, []), states, 'absent: every state');
  assert.deepEqual(
    optionsOf({ field: 'status', kind: 'chips', options: ['done', 'planned', 'unknown'] }, fm, meta, []).map((o) => o.value),
    ['done', 'planned'],
    'CHIPS OPTIONS: ONLY THE LISTED STATES, IN THEIR ORDER',
  );
  const closed = { name: 'level', type: 'text', options: [{ value: 'a', label: 'A' }, { value: 'b', label: 'B' }] } as any;
  assert.deepEqual(optionsOf({ field: 'level', kind: 'chips', options: ['b'] }, closed, meta, []), [{ value: 'b', label: 'B' }], 'a closed list too');
  assert.ok(BLOCK_PROPS['filter-panel@1'].safeParse({ targets: ['list'], fields: [{ field: 'status', kind: 'chips', options: ['done'] }] }).success);
  assert.ok(!BLOCK_PROPS['filter-panel@1'].safeParse({ targets: ['list'], fields: [{ field: 'status', kind: 'chips', options: [] }] }).success, 'at least one');
  const t = 'oakridge-tutoring';
  const add = (fl: any) => (f: any) => (withPanel(f), f.pages['page.learners'].layout.children[0].props.fields.push(fl));
  assert.deepEqual(bundleFor(t, add({ field: 'status', kind: 'chips', options: ['active'] })).errors, []);
  const onText = bundleFor(t, add({ field: 'last_name', kind: 'text', options: ['x'] })).errors;
  assert.ok(onText.some((e) => e.code === 'ui.filter.options_without_chips' && e.params.field === 'last_name'), `OPTIONS ON A NON-CHIPS WIDGET ARE REFUSED ${JSON.stringify(onText)}`);
});

test('G-PCL-11: panel tokens default to the block look, and the panel rule outranks the shell\'s .block rule', async () => {
  const { compileTheme, listTenants, loadTenant } = await import('@s4/compiler');
  for (const name of listTenants()) {
    const f = loadTenant(name);
    const t = compileTheme(core.tokens, core.resolver, f.theme, 'light', 'comfortable', f.packTheme);
    assert.equal(t['panel.border'], t['color.surface.border'], name);
  }
  const { readFileSync } = await import('node:fs');
  const { join } = await import('node:path');
  const css = readFileSync(join(import.meta.dirname, '..', '..', 'web', 'src', 'blocks', 'filter-panel', 'styles.css'), 'utf8');
  // `.filter-panel` alone ties with `.block` and loses to it (the shell's styles load later)
  assert.match(css, /\n\.block\.filter-panel \{ background: var\(--panel-background\); border-color: var\(--panel-border\); \}/);
  const web = readFileSync(join(import.meta.dirname, '..', '..', 'web', 'src', 'blocks', 'filter-panel', 'web.tsx'), 'utf8');
  assert.equal(web.split('className="fp-chevron"').length - 1, 3, 'a chevron on the panel summary, on More filters and on a values widget');
});
