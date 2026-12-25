// The planning form (G-PCB-13, G-PCB-14): what the preview of a new session says without refusing it (the tutor's and
// the learner's availability, the room's seats) shows at the input it is about, in words and with a tone, and never
// stops the save; the form asks for the programme, levels, subjects, specialties and class of a session or a series,
// several levels or subjects as a list of ids. The state names are the server's (crates/mod-occurrences/src/checks.rs).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createElement as h } from 'react';
import { compileScreen, loadCalls } from '@s4/compiler';
import { checksOf, fixedForm, optionLabel } from '@s4/runtime';
import { addSessionCreate } from '../session-create.ts';
import { bundleFor, core } from './helpers.ts';
import { html, recordsCtx, textOf } from './native-render.ts';

const { RouteFormView } = await import('../../native/src/blocks/records/route-form.tsx');
const { RouteFormBlock } = await import('../../web/src/route-form-block.tsx');

const TENANT = 'oakridge-tutoring';
const web = core.clients.find((c) => c.id === 'web-1')!;
const SUBJECTS = { query: 'q.classrooms.list', value: 'id', label: 'name' };
const build = (mutate?: (form: any) => void) =>
  bundleFor(TENANT, (f) => {
    addSessionCreate(f);
    const find = (v: any): any => (Array.isArray(v) ? v.map(find).find(Boolean) : v && typeof v === 'object' ? (v.id === 'session_form' ? v : Object.values(v).map(find).find(Boolean)) : undefined);
    const form = find(f.pages['page.sessions'].layout);
    form.props.sources.subject_ids = { ...SUBJECTS };
    mutate?.(form);
  });
const docIn = (locale: string) => compileScreen(build().bundle, { roles: ['coordinator'], size: 'compact', client: web, locale: locale as any, route: 'page.sessions' }).doc as any;
const doc = docIn('en');
const nodeOf = (v: any): any => (Array.isArray(v) ? v.map(nodeOf).find(Boolean) : v && typeof v === 'object' ? (v.id === 'session_form' ? v : Object.values(v).map(nodeOf).find(Boolean)) : undefined);
const node = nodeOf(doc.root);
const decl = doc.calls['occurrences.create'];
const ctx = recordsCtx({ doc, s: (k: string, f?: string) => doc.strings[k] ?? f ?? k, scope: { params: {} } });
const CHECKS = { provider_id: { state: 'unavailable' }, beneficiary_id: { state: 'unknown' }, classroom_id: { seats: 4, expected: 6, fits: false } };
const draw = (over: Record<string, unknown> = {}) =>
  html(h(RouteFormView, { node, ctx, decl, values: {}, set() {}, submit() {}, saving: false, preview: { state: 'ok', answer: { ok: true, body: { dry_run: true, checks: CHECKS } } }, answered: null, ...over } as any));
const shown = decl.input;

test('G-PCB-13: each check is told at the input it is about, in words with its numbers, and the save stays open', () => {
  const out = draw();
  const at = (name: string) => textOf(out.split(`data-testid="ff-notes-${name}"`)[1]?.split('</div></div>')[0] ?? '');
  assert.match(at('provider_id'), /The tutor has not declared this time as available\./, 'G-PCB-13: the tutor is warned about at the tutor');
  assert.match(at('beneficiary_id'), /The learner's availability is not known\./);
  assert.match(at('classroom_id'), /The room is too small\. Seats: 4\. People expected: 6\./);
  assert.doesNotMatch(out, /role="alert"/, 'nothing is refused');
  assert.doesNotMatch(out, /aria-disabled="true"[^>]*>[^<]*<[^>]*>Save/, 'the save stays open');
  assert.doesNotMatch(draw({ preview: { state: 'idle', answer: null } }), /ff-notes/, 'nothing is told before a preview');
  assert.doesNotMatch(draw({ answered: { ok: true, body: {} } }), /ff-notes/, 'nor once saved');
});

test('G-PCB-13: a check on an input the page fixes is told above the form', () => {
  const fixed = { ...node, block: 'route-form@2', props: { ...node.props, values: { provider_id: "'t1'" } } };
  const out = draw({ node: fixed });
  assert.doesNotMatch(out, /ff-notes-provider_id/);
  assert.match(textOf(out.split('data-testid="ff-notes-form"')[1] ?? ''), /The tutor has not declared this time/, 'G-PCB-13: a fixed tutor is warned about too');
});

test('G-PCB-13: every state the server answers has its tone and its words in each language', () => {
  const states = [...readFileSync(new URL('../../../../crates/mod-occurrences/src/checks.rs', import.meta.url), 'utf8').matchAll(/Availability::\w+ => "(\w+)"/g)].map((m) => m[1]);
  assert.deepEqual(states, ['available', 'unavailable', 'unknown']);
  assert.deepEqual(Object.keys(decl.checks).sort(), [...states, 'fits', 'too_small'].sort(), 'G-PCB-13: a state the server answers has no tone');
  const css = readFileSync(new URL('../../web/src/styles.css', import.meta.url), 'utf8');
  for (const tone of Object.values<string>(decl.checks)) assert.ok(css.includes(`.tone-${tone} {`), `G-PCB-13: the web has no colour for ${tone}`);
  for (const l of ['en', 'fr']) {
    const s = docIn(l).strings;
    for (const who of ['provider_id', 'beneficiary_id']) for (const x of states) assert.ok(s[`call.occurrences.create.check.${who}.${x}`], `${l} ${who} ${x}`);
    for (const x of ['fits', 'too_small']) assert.ok(s[`call.occurrences.create.check.classroom_id.${x}`], `${l} ${x}`);
    for (const c of ['occurrences.create', 'series.create']) assert.ok(s[`call.${c}.check.subject_ids.missing`], `${l} ${c}`);
  }
});

test('G-PCB-13: an answer without checks, a room not asked for or a state not declared tells nothing', () => {
  const of = (body: any) => checksOf(decl, body, [], {});
  assert.deepEqual(of(undefined), []);
  assert.deepEqual(of({ checks: null }), []);
  assert.deepEqual(of({ checks: { classroom_id: null, provider_id: { state: 'constructor' }, beneficiary_id: 'x' } }), []);
  assert.deepEqual(of({ checks: { classroom_id: { seats: 8, expected: 6, fits: true } } }), [{ input: 'classroom_id', state: 'fits', tone: 'success', params: { seats: '8', expected: '6' } }]);
});

test('G-PCB-14: levels and subjects go as lists of ids, on one session and on a series', () => {
  for (const id of ['occurrences.create', 'series.create']) {
    const f = fixedForm(loadCalls()[id] as any, undefined, { programme_id: 'p1', level_ids: 'l1', subject_ids: 's1,s2', class_name: '6B' }, {});
    assert.equal(f.body.programme_id, 'p1', id);
    assert.deepEqual(f.body.level_ids, ['l1'], `G-PCB-14: ${id} sends one level as a list`);
    assert.deepEqual(f.body.subject_ids, ['s1', 's2'], `G-PCB-14: ${id} sends its subjects`);
    assert.equal(f.body.class_name, '6B');
    assert.equal('specialty_ids' in f.body, false, 'nothing chosen is not sent');
  }
});

test('G-PCB-14: a tutoring session without a subject is warned about, a meeting is not, and both can be saved', () => {
  const missing = (values: Record<string, string>) => checksOf(decl, {}, shown, values).map((c) => `${c.input}:${c.state}`);
  assert.deepEqual(missing({}), ['subject_ids:missing'], 'G-PCB-14: a session without a subject is told');
  assert.deepEqual(missing({ kind: 'tutorial' }), ['subject_ids:missing']);
  assert.deepEqual(missing({ kind: 'meeting' }), []);
  assert.deepEqual(missing({ subject_ids: 's1' }), []);
  assert.equal(shown.find((i: any) => i.name === 'subject_ids').required, undefined, 'the save does not wait for it');
});

test('G-PCB-14: a list picks from a source, whose rows it names by id; the web form draws it as one labelled field', () => {
  assert.deepEqual(build().errors, []);
  const codes = build((form) => (form.props.sources.subject_ids.value = 'name')).errors.map((e) => `${e.code}:${e.params.input}`);
  assert.ok(codes.includes('ui.call.list_source_id:subject_ids'), 'G-PCB-14: a list source sends ids');
  const out = html(h(RouteFormBlock as any, { node, ctx: { ...ctx, doc } }));
  assert.match(out, /<label for="session_form-subject_ids"[^>]*>Subjects<\/label>/);
  assert.match(out, /<input id="session_form-subject_ids" role="combobox"/, 'G-PCB-14: subjects are picked in the web form');
  assert.match(out, /<input id="session_form-level_ids" disabled=""/, 'no source, nothing to pick');
  assert.match(draw(), /aria-label="Subjects"/);
});

test('an option held in several languages is named in the reader\'s, else by what it has', () => {
  const row = { id: 'r1', labels: { en: 'Maths', fr: 'Mathématiques' }, name: 'Room 1' };
  assert.equal(optionLabel(row, 'labels', 'fr-FR'), 'Mathématiques');
  assert.equal(optionLabel(row, 'labels', 'de'), 'Maths');
  assert.equal(optionLabel(row, 'name', 'fr'), 'Room 1');
  assert.equal(optionLabel(row, 'none', 'fr'), 'r1');
});

test('G-PCB-21: a person is one field on web and native: a combobox with its label, no search box above it', () => {
  const api = { kind: 'records', queries: { 'q.people.tutors': { kind: 'directory' } } };
  const people = { ...node, props: { ...node.props, sources: { ...node.props.sources, provider_id: { query: 'q.people.tutors', value: 'id', label: 'display_name' } } } };
  const over = { ...ctx, doc, api };
  const webOut = html(h(RouteFormBlock as any, { node: people, ctx: over }));
  const field = webOut.split('data-input="provider_id"')[1].split('data-input=')[0];
  assert.equal((field.match(/<(input|select)/g) ?? []).length, 1, 'G-PCB-21: the web form draws one control for a person');
  assert.match(field, /<label for="session_form-provider_id"[^>]*>Tutor<\/label><input id="session_form-provider_id" role="combobox"/);
  const nat = html(h(RouteFormView, { node: people, ctx: over, decl, values: {}, set() {}, submit() {}, saving: false, preview: { state: 'idle', answer: null }, answered: null } as any));
  const nfield = nat.split('data-testid="ff-provider_id"')[1].split('data-testid="ff-beneficiary_id"')[0];
  assert.equal((nfield.match(/<input/g) ?? []).length, 1, 'G-PCB-21: the native form draws one control for a person');
  assert.match(nfield, /role="combobox"/);
  assert.doesNotMatch(nfield, /role="radio"/);
});
