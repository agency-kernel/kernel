// G56: the creation chooser posts one declared call per kind of session. Each chooser option opens the one-session
// form (`occurrences.create`) with its kind, and a meeting's type, in the address; the form (route-form@2 `values`)
// sends them fixed with every preview and write, never lays them out, and shows only that kind's inputs (`only_if`
// on `kind` in fixtures/core/calls.yaml). A client without route-form@2 would post without them: it gets the update
// notice. The planning server test `route_inputs_are_what_the_handlers_read` checks every input against the handler.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, loadCalls } from '@s4/compiler';
import { fixedForm } from '@s4/runtime';
import { addKindChooser, SESSION_KINDS } from '../session-create.ts';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const web = core.clients.find((c) => c.id === 'web-1')!;
const build = (mutate?: (f: any) => void) => bundleFor(TENANT, (f) => (addKindChooser(f), mutate?.(f)));
const doc = (client = web) => compileScreen(build().bundle, { roles: ['coordinator'], size: 'expanded', client, locale: 'en', route: 'page.sessions' }).doc as any;
const node = (d: any, id: string): any => {
  const find = (v: any): any => (Array.isArray(v) ? v.map(find).find(Boolean) : v && typeof v === 'object' ? (v.id === id && v.type === 'block' ? v : Object.values(v).map(find).find(Boolean)) : undefined);
  return find(d.root);
};
/** What a session is about (G-PCB-14), and whether it may fall on a closed day (G-PCW-42): asked for every kind. */
const ABOUT = ['programme_id', 'level_ids', 'subject_ids', 'specialty_ids', 'class_name', 'allow_closed_day'];
const decl = () => loadCalls()['occurrences.create'] as any;

test('G56: the chooser offers one option per kind, each opening the create form with its kind in the address', () => {
  const { errors } = build();
  assert.deepEqual(errors, [], 'G56: the kind chooser and its form validate');
  const d = doc();
  const options = node(d, 'kinds').props.options;
  assert.deepEqual(options.map((o: any) => o.id), SESSION_KINDS.map((k) => k.id));
  for (const o of options) assert.equal(o.call, 'occurrences.create');
  assert.deepEqual(options.find((o: any) => o.id === 'welcome').args, { new: "'1'", kind: "'meeting'", meeting_type: "'welcome'" });
  const form = node(d, 'session_form');
  assert.equal(form.block, 'route-form@2');
  assert.deepEqual(form.props.values, { kind: 'params.kind', meeting_type: 'params.meeting_type' });
});

test('G56: each kind asks only its inputs and sends its kind fixed', () => {
  const shown = (fixed: Record<string, string>) => fixedForm(decl(), undefined, {}, fixed).shown.map((i) => i.name);
  const common = ['site_id', 'provider_id', 'beneficiary_id', 'classroom_id', 'engagement_id', 'title', 'starts_at', 'ends_at', 'delivery_mode', ...ABOUT];
  assert.deepEqual(shown({ kind: 'tutorial', meeting_type: '' }), common, 'G56: a one-to-one session asks no meeting or event input');
  assert.deepEqual(shown({ kind: 'meeting', meeting_type: 'information' }), [...common.slice(0, 8), 'audience', 'max_participants', 'theme_id', 'delivery_mode', ...ABOUT]);
  assert.deepEqual(shown({ kind: 'field_event', meeting_type: '' }), [...common.slice(0, 8), 'max_participants', 'theme_id', 'event_type_id', 'activity_id', 'budget_other', 'delivery_mode', ...ABOUT]);
  // a fixed value is sent and cannot be changed by the form: a value typed under its name is not what is sent
  const f = fixedForm(decl(), undefined, { kind: 'tutorial', meeting_type: 'welcome', title: 'Open day', audience: 'guardians', budget_other: '40' }, { kind: 'meeting', meeting_type: 'information' });
  assert.equal(f.body.kind, 'meeting', 'G56: the fixed kind is sent, not the form value');
  assert.equal(f.body.meeting_type, 'information', 'G56: the fixed meeting type is sent, not the form value');
  assert.equal(f.body.audience, 'guardians');
  assert.equal(f.body.budget_other, undefined, 'G56: an input of another kind is not sent');
  // an empty fixed value is not sent (the route keeps its default), and still not laid out
  const t = fixedForm(decl(), undefined, {}, { kind: 'tutorial', meeting_type: '' });
  assert.equal('meeting_type' in t.body, false);
  assert.equal(t.body.kind, 'tutorial');
});

test('G56: fixed values are inputs of the call, never laid out, read from a declared parameter or a literal', () => {
  const codes = (mutate: (form: any, page: any) => void) =>
    build((f) => {
      const page = f.pages['page.sessions'];
      const find = (v: any): any => (Array.isArray(v) ? v.map(find).find(Boolean) : v && typeof v === 'object' ? (v.id === 'session_form' ? v : Object.values(v).map(find).find(Boolean)) : undefined);
      mutate(find(page.layout), page);
    }).errors.map((e) => `${e.code}:${e.params.input ?? e.params.field}`);
  assert.ok(codes((form) => (form.props.values.colour = "'red'")).includes('ui.call.unknown_input:colour'), 'G56: a fixed value names an input of the call');
  assert.ok(codes((form) => (form.props.inputs = ['title', 'kind'])).includes('ui.call.fixed_input_laid_out:kind'), 'G56: a fixed input is not laid out');
  assert.ok(codes((_, page) => delete page.params.kind).includes('ui.form.value_unknown_param:kind'), 'G56: a fixed value reads a declared parameter');
  assert.ok(codes((form) => (form.props.values.kind = 'row.kind')).includes('ui.form.value_no_row:kind'), 'G56: a call form has no row');
});

test('G56: a client without route-form@2 gets the update notice, never a form posting without the fixed kind', () => {
  const old = { ...web, id: 'web-old', blocks: web.blocks.filter((b: string) => b !== 'route-form@2') };
  const form = node(doc(old as any), 'session_form');
  assert.equal(form?.block, 'notice@1', 'G56: route-form@2 has no downgrade');
});

test('G-PCB-11: a planning form can send the pair, fixed from a pair page or picked, on one session and on a series', () => {
  const pair = '00000000-0000-4000-8000-0000000e0001';
  assert.equal(fixedForm(decl(), undefined, {}, { kind: 'tutorial', engagement_id: pair }).body.engagement_id, pair, 'G-PCB-11: a fixed pair is sent');
  assert.equal(fixedForm(decl(), undefined, { engagement_id: pair }, { kind: 'tutorial' }).body.engagement_id, pair, 'G-PCB-11: a picked pair is sent');
  const series = loadCalls()['series.create'] as any;
  assert.ok(series.input.some((i: any) => i.name === 'engagement_id' && i.type === 'ref'), 'G-PCB-11: a series takes its pair too');
});
