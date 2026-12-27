// k-bulk-picker-r2 (G-PCW-50 follow-up): one list for every picked row. A bulk action asks a single reference (a list
// of references is refused), and a reference whose list depends on a field of each row only where the command fixes
// that field (the bulk cancel with a reason, whose list depends on each session's mode, is refused); the picker's query
// searches its list and serves id and the target's display, as a form's picker does.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { bundleFor, core } from './helpers.ts';

const T = 'oakridge-tutoring';
const REASONS = 'q.kresp.reasons';
const SITES = 'q.kresp.sites';
const ROLE = 'coordinator';
// the absence answer's reason list depends on the absent party, which the command fixes ('provider')
const ABSENT = 'occurrence.absent_provider';
type Ask = Record<string, unknown>;
type Opts = { query?: object; grant?: boolean; command?: string; update?: boolean };
/** The sessions page (or, for an update, the learners page) with a bulk bar over its table asking `ask`. */
const withBar =
  (ask: Ask[], opts: Opts = {}) =>
  (f: any) => {
    f.tenant.queries[REASONS] = opts.query ?? { entity: 'option_value', kind: 'list', fields: ['id', 'label'] };
    f.tenant.queries[SITES] = { entity: 'org_unit', kind: 'list', fields: ['id', 'name'] };
    const role = opts.update ? 'manager' : ROLE;
    if (opts.grant !== false) f.cedar.roles[role].queries.push(REASONS, SITES);
    f.tenant.commands.push(ABSENT);
    f.cedar.roles[ROLE].commands.push(ABSENT);
    const action = opts.update ? { update: true, label: 'Set', ask } : { command: opts.command ?? ABSENT, ask };
    f.pages[opts.update ? 'page.learners' : 'page.sessions'].layout.children.unshift({ type: 'block', id: 'bulk', block: 'bulk-bar@1', props: { targets: ['list'], actions: [action] } });
  };
const codes = (ask: Ask[], opts: Opts = {}) => bundleFor(T, withBar(ask, opts)).errors.map((e) => `${e.code}:${e.params.field ?? e.params.query ?? ''}`);
const has = (ask: Ask[], code: string, message: string, opts: Opts = {}) => {
  const got = codes(ask, opts);
  assert.ok(got.includes(code), `${message}: ${got.join(' ')}`);
};const PICKED = { field: 'reason_id', required: true, picker: { query: REASONS } };

test('k-bulk-picker-r2: one list for every picked row: a source depending on a field of the row is refused', () => {
  // the cancel reason's list depends on each session's delivery mode, which cancel does not fix
  has([PICKED], 'ui.bulk.ref_depends_on_row:reason_id', 'A REFERENCE LISTED BY A FIELD OF THE ROW IS REFUSED', { command: 'occurrence.cancel' });
  // absent_provider fixes the absent party its list depends on: one list for all
  assert.deepEqual(codes([PICKED]), [], 'A PARTY THE COMMAND FIXES GIVES ONE LIST');
});

test('k-bulk-picker-r2: a list of references is not asked', () => {
  const f = core.records.occurrence.fields.absence_reason_id;
  const was = f.list;
  f.list = true;
  try {
    has([PICKED], 'ui.bulk.ref_list_not_asked:reason_id', 'A LIST OF REFERENCES SET BY AN INPUT IS NOT ASKED');
  } finally {
    if (was === undefined) delete f.list;
    else f.list = was;
  }
});

test('k-bulk-picker-r2: the picker searches its list and draws each record by the target display', () => {
  assert.deepEqual(codes([PICKED]), [], 'A PICKED REFERENCE COMPILES');
  has([PICKED], 'ui.form.picker_missing_field:label', 'THE PICKER QUERY READS THE TARGET DISPLAY', { query: { entity: 'option_value', kind: 'list', fields: ['id'] } });
  has([PICKED], 'ui.form.picker_missing_field:id', 'THE PICKER QUERY READS THE ID', { query: { entity: 'option_value', kind: 'list', fields: ['label'] } });
  const t = core.records.option_value.list;
  const was = t.search;
  t.search = [];
  try {
    has([PICKED], 'ui.query.no_search:q.kresp.reasons', 'A LIST WITH NO SEARCH IS NO PICKER');
  } finally {
    t.search = was;
  }
});

test('k-bulk-picker-r2: the records contract names the field each input is set into and what the command fixes', () => {
  const c = core.records.occurrence.commands.absent_provider;
  assert.deepEqual(c.refFields, { reason_id: 'absence_reason_id' }, 'AN INPUT KNOWS THE REFERENCE FIELD IT IS SET INTO');
  assert.deepEqual(c.fixed, ['absent_party']);
  assert.deepEqual(core.records.occurrence.fields.absence_reason_id.depends, ['absent_party']);
});

test('k-bulk-picker-r2: a source that depends on the caller\u2019s roles is one list for every row', () => {
  const f = core.records.occurrence.fields.absence_reason_id;
  const was = f.depends;
  f.depends = [...(was ?? []), '$roles'];
  try {
    assert.deepEqual(codes([PICKED]), [], 'A SOURCE BY THE CALLER ROLES IS ONE LIST');
  } finally {
    f.depends = was;
  }
});
