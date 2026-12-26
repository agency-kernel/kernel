// k-form-start-values (G-PCW-12): what a route form's inputs start with, from its address; shown and freely changed.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, loadCalls } from '@s4/compiler';
import { fixedForm, startValues } from '@s4/runtime';
import type { DocCall } from '@s4/schema';
import { addKindChooser } from '../session-create.ts';
import { bundleFor, core } from './helpers.ts';

const decl: DocCall = { method: 'POST', path: '/v1/x', input: [
  { name: 'kind', type: 'choice', required: true, options: ['one', 'two'] },
  { name: 'day', type: 'date' }, { name: 'at', type: 'time' }, { name: 'start', type: 'int', widget: 'minutes' },
  { name: 'begins', type: 'datetime' }, { name: 'places', type: 'int' }, { name: 'title', type: 'text' },
  { name: 'who', type: 'ref' }, { name: 'levels', type: 'list' },
] };

test('an input starts with the value given, as it shows it, and the form sends what is typed over it', () => {
  const v = startValues(decl, undefined, { kind: 'two', day: '2028-02-29', at: '16:30:00', start: '17:30', begins: '2027-03-04T09:15', places: '12', title: ' Open day ' });
  assert.deepEqual(v, { kind: 'two', day: '2028-02-29', at: '16:30', start: '17:30', begins: '2027-03-04T09:15', places: '12', title: 'Open day' });
  assert.equal(fixedForm(decl, undefined, { ...v, title: 'Other' }, {}).body.title, 'Other');
  // an instant is shown in the zone the input is read in, and goes out as the same instant
  const at = startValues(decl, undefined, { begins: '2027-03-04T09:15:00Z' });
  assert.equal(fixedForm(decl, undefined, at, {}).body.begins, '2027-03-04T09:15:00.000Z');
});

test('START REFUSED: a value the input cannot hold leaves it as it was', () => {
  const bad = { kind: 'three', day: '2027-02-30', at: '25:00', start: '1050', begins: '2027-03-04', places: '1e3', title: '  ', who: '018f0000-0000-7000-8000-000000000001', levels: 'a,b', nosuch: 'x' };
  assert.deepEqual(startValues(decl, undefined, bad), { kind: 'one' }, 'START REFUSED');
});

test('START HIDDEN: only an input the form lays out and does not fix takes a start', () => {
  assert.deepEqual(startValues(decl, ['day'], { day: '2027-03-04', title: 'Unseen' }), { kind: 'one', day: '2027-03-04' }, 'START HIDDEN: sent and never shown');
  assert.deepEqual(startValues(decl, undefined, { title: 'Start' }, { title: 'Fixed' }), { kind: 'one' });
});

const TENANT = 'oakridge-tutoring';
const find = (v: any): any => (Array.isArray(v) ? v.map(find).find(Boolean) : v && typeof v === 'object' ? (v.id === 'session_form' ? v : Object.values(v).map(find).find(Boolean)) : undefined);
const build = (start: Record<string, string>, more: (props: any) => void = () => {}) =>
  bundleFor(TENANT, (f: any) => {
    addKindChooser(f);
    const form = find(f.pages['page.sessions'].layout);
    form.props.start_values = start;
    more(form.props);
  });

test('a page declares starts for inputs the reader can change, from its parameters or literals', () => {
  const codes = (start: Record<string, string>, more?: (props: any) => void) => build(start, more).errors.map((e) => `${e.code}:${e.params.input ?? e.params.field}`);
  assert.deepEqual(codes({ title: "'Open day'", starts_at: 'params.kind' }), []);
  assert.deepEqual(codes({ colour: "'red'" }), ['ui.call.unknown_input:colour']);
  assert.deepEqual(codes({ provider_id: 'params.kind' }), ['ui.call.start_not_editable:provider_id'], 'START PICKED: a record is not started from an address');
  assert.deepEqual(codes({ kind: "'meeting'" }), ['ui.call.start_not_editable:kind'], 'a fixed input has no start');
  assert.deepEqual(codes({ title: "'x'" }, (p) => (p.inputs = ['starts_at'])), ['ui.call.start_not_editable:title']);
  assert.deepEqual(codes({ title: 'params.nosuch' }), ['ui.form.value_unknown_param:title']);
  assert.deepEqual(codes({ title: 'row.title' }), ['ui.form.value_no_row:title']);
  const web = core.clients.find((c) => c.id === 'web-1')!;
  const doc = compileScreen(build({ title: "'Open day'" }).bundle, { roles: ['coordinator'], size: 'expanded', client: web, locale: 'en', route: 'page.sessions' }).doc as any;
  assert.deepEqual(find(doc.root).props.start_values, { title: "'Open day'" });
  assert.ok(loadCalls()['occurrences.create']);
});
