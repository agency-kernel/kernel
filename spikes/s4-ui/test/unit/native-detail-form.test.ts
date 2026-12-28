// Native records detail and form (lane KN-2, family records-detail-form): detail@1 renders its catalogue cases
// (web/src/blocks/detail/examples.yaml) with folding sections and its states; form@2 renders a fixture tenant's edit
// form (the same props the web form takes) with one input per field kind, each refusal at its field, the rest at form
// level, and a disabled submit when the command is not offered.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createElement as h } from 'react';
import { parse } from 'yaml';
import { BLOCK_PROPS } from '@s4/schema';
import { html, recordsCtx, textOf } from './native-render.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const { DetailView } = await import('../../native/src/blocks/records/detail.tsx');
const { FormView } = await import('../../native/src/blocks/records/form.tsx');
const logic = await import('../../native/src/blocks/records/logic.ts');

const f = (name: string, type: string, label: string, extra: Record<string, unknown> = {}) => ({ name, type, nullable: true, required: false, label, rules: {}, options: [], ...extra });
const META = {
  entity: 'person',
  label: 'Person',
  fields: [
    f('display_name', 'string', 'Name', { required: true }),
    f('phone', 'string', 'Phone'),
    f('team', 'string', 'Team', { options: [{ value: 't1', label: 'Blue team' }] }),
    f('hours_week', 'decimal', 'Hours a week'),
    f('first_name', 'string', 'First name', { required: true }),
    f('last_name', 'string', 'Last name'),
    f('level', 'int', 'Level', { rules: { min: 1, max: 5 } }),
    f('mode', 'string', 'Mode', { options: [{ value: 'online', label: 'Online' }, { value: 'onsite', label: 'On site' }] }),
    f('email', 'string', 'Email', { rules: { format: 'email' } }),
    f('birth_date', 'date', 'Birth date'),
    f('notes', 'text', 'Notes'),
  ],
  states: [],
  status_field: null,
  commands: {},
  messages: { 'reason.record.too_long': '{field} is too long' },
} as any;
const ROW = { id: 'p1', display_name: 'Ada Moss', phone: '+33 1 23 45 67 89', team: 't1', hours_week: 12, can: {} };
const data = (rows: any[], over: Record<string, unknown> = {}) => ({ res: { rows, can: {} }, loading: false, error: null, ...over }) as any;
const cases = parse(readFileSync(join(SPIKE, 'web/src/blocks/detail/examples.yaml'), 'utf8')).cases as { id: string; node: any }[];

test('detail@1 catalogue cases: labels from the metadata, option labels, folded sections show only their heading', () => {
  assert.ok(cases.length >= 2);
  for (const c of cases) {
    assert.ok(BLOCK_PROPS['detail@1'].safeParse(c.node.props).success, c.id);
    const out = textOf(html(h(DetailView, { node: { ...c.node, actions: [] }, ctx: recordsCtx(), meta: META, data: data([ROW]) })));
    assert.ok(out.includes('Contact') && out.includes('Work'), `${c.id}: section headings`);
    assert.ok(out.includes('Name') && out.includes('Ada Moss'), `${c.id}: a field and its value`);
  }
  const open = textOf(html(h(DetailView, { node: { ...cases.find((c) => c.id === 'sections')!.node, actions: [] }, ctx: recordsCtx(), meta: META, data: data([ROW]) })));
  assert.ok(open.includes('Blue team'), 'an option value shows its label');
  const folded = html(h(DetailView, { node: { ...cases.find((c) => c.id === 'collapsible')!.node, actions: [] }, ctx: recordsCtx(), meta: META, data: data([ROW]) }));
  assert.match(folded, /aria-expanded="false"/, 'the folded section is a disclosure, closed');
  assert.ok(!textOf(folded).includes('Blue team'), 'a folded section hides its fields');
  assert.ok(textOf(folded).includes('Ada Moss'), 'the open section shows its fields');
});

test('detail states: loading, the reason as an alert, nothing without a record; actions by the record flags', () => {
  const node = { ...cases[0].node, actions: [{ kind: 'command', command: 'person.archive_x', label: 'Retire' }] };
  assert.match(html(h(DetailView, { node, ctx: recordsCtx(), meta: META, data: data([], { loading: true }) })), /aria-busy="true"/);
  const err = html(h(DetailView, { node, ctx: recordsCtx(), meta: META, data: data([], { error: { code: 'access.query_denied', params: { query: 'q.me.profile' } } }) }));
  assert.match(err, /role="alert"/);
  assert.match(textOf(err), /You cannot see this list/);
  assert.equal(html(h(DetailView, { node, ctx: recordsCtx(), meta: META, data: data([]) })), '');
  const off = textOf(html(h(DetailView, { node, ctx: recordsCtx(), meta: META, data: data([ROW]) })));
  assert.match(off, /Retire.*Not available/, 'a command the record does not offer shows why');
});

// ---- form@2, from a fixture tenant's edit page (the props the web form takes)
const edit = parse(readFileSync(join(SPIKE, 'fixtures/tenants/lumen-learning/pages/learner_edit.yaml'), 'utf8')).layout.children[0];
const view = (over: Record<string, unknown> = {}) =>
  html(
    h(FormView, {
      node: { ...edit, props: { ...edit.props, title: 'Change', layout: edit.props.layout.map((g: any) => ({ ...g, group: 'Group' })) } },
      ctx: recordsCtx(),
      meta: META,
      values: { first_name: 'Ada', level: 3, mode: 'online' },
      labels: {},
      outcome: null,
      touched: new Set<string>(),
      afterSubmit: false,
      state: 'idle',
      enabled: true,
      change() {},
      submit() {},
      ...over,
    } as any),
  );

test('form@2 fixture case: one input per field kind, required marks, a scale for a short int range', () => {
  assert.ok(BLOCK_PROPS['form@2'].safeParse(edit.props).success);
  const out = view();
  assert.match(out, /role="form"/);
  assert.ok(textOf(out).includes('First name *'), 'a required field is marked');
  assert.match(out, /data-testid="ff-scale"/, 'level 1–5 is a scale of choices');
  assert.equal((out.match(/role="radio"/g) ?? []).length, 5 + 2, 'five scale steps and two mode options');
  assert.match(out, /aria-checked="true"[^>]*aria-label="Online"|aria-label="Online"[^>]*aria-checked="true"/, 'the current option is chosen');
  assert.match(out, /placeholder="YYYY-MM-DD"/, 'a day input');
  assert.match(out, /<textarea/, 'the textarea widget');
  assert.match(out, /inputmode="email"|type="email"/, 'an email keyboard for the email rule');
});

test('form refusals: at their field once touched or submitted, the rest at form level; submit disabled when not offered', () => {
  const outcome = { ok: false, errors: [{ code: 'record.too_long', params: { field: 'first_name' } }, { code: 'access.forbidden', params: {} }], error: { code: 'record.too_long', params: { field: 'first_name' } } };
  const quiet = textOf(view({ outcome }));
  assert.ok(!quiet.includes('First name is too long'), 'an untouched field shows no refusal before submit');
  const shown = view({ outcome, afterSubmit: true });
  assert.ok(textOf(shown).includes('First name is too long'), 'the refusal at its field, labelled');
  assert.match(shown, /data-testid="ff-error-first_name"/);
  assert.match(shown, /data-testid="form-error"/, 'a refusal naming no shown field is at form level');
  assert.match(view({ enabled: false }), /aria-disabled="true"|disabled=""/, 'submit disabled when the command is not offered');
});

test('form logic: wall times in a zone across a clock change, scale bounds, multiple choices, number box', () => {
  assert.equal(logic.fromLocalInput('2026-03-29T03:30', 'Europe/Paris'), '2026-03-29T01:30:00.000Z');
  assert.equal(logic.localInput('2026-03-29T01:30:00.000Z', 'Europe/Paris'), '2026-03-29T03:30');
  assert.equal(logic.fromLocalInput('2026-03-2', 'Europe/Paris'), '', 'a partly typed time sends nothing');
  assert.deepEqual(logic.scaleOf(1, 5), [1, 2, 3, 4, 5]);
  assert.equal(logic.scaleOf(0, 11), null, 'a wide range is a number box');
  assert.equal(logic.scaleOf(null, 5), null);
  assert.deepEqual(logic.toggled(['a', 'b', 'c'], ['c'], 'a', true), ['a', 'c'], 'in the options order');
  assert.deepEqual(logic.toggled(['a', 'b', 'c'], ['a', 'c'], 'c', false), ['a']);
  assert.equal(logic.intOf(''), null);
  assert.equal(logic.intOf(' 42 '), 42);
  assert.equal(logic.intOf('4x'), '4x', 'not a number: kept, the server refuses it at the field');
});

test('no DOM in the native detail and form', () => {
  for (const file of ['records/detail.tsx', 'records/form.tsx', 'records/inputs.tsx']) {
    const src = readFileSync(join(SPIKE, 'native/src/blocks', file), 'utf8').replace(/\/\/.*$|\/\*[\s\S]*?\*\//gm, '');
    assert.doesNotMatch(src, /\b(document|window)\b/, file);
  }
});

test('k-offline-queue: a save kept on this phone says so, as a status, and only then', () => {
  const kept = view({ waiting: true });
  assert.match(kept, /role="status"[^>]*data-testid="form-waiting"|data-testid="form-waiting"[^>]*role="status"/, 'OFFLINE: A KEPT SAVE DOES NOT SAY IT WAITS');
  assert.ok(!view().includes('form-waiting'), 'OFFLINE: A FORM SAYS IT WAITS WITH NOTHING KEPT');
});
