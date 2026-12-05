// G25: table cell formats. `steps` shows a row's steps (onboarding) done or not, in the column's configured order;
// a `pill` column's `tone_map` gives each value its tone, and a value the map lacks (or a tone outside the registry)
// is neutral. Both are column config, kept closed and carried to the compiled document with labels localised.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { BLOCK_PROPS } from '@s4/schema';
import { FORMATS, formatValue, pillTone, stepsOf } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';

const STEPS = [
  { key: 'email', label: 'Email', icon: 'mail' },
  { key: 'contract', label: 'Contract' },
  { key: 'photo', label: 'Photo' },
];

test('steps: a map of step -> done, in the configured order; a step the value lacks is not done', () => {
  const v = { photo: true, email: 1, extra: true };
  assert.deepEqual(stepsOf(v, { steps: STEPS }), [
    { key: 'email', label: 'Email', icon: 'mail', met: true },
    { key: 'contract', label: 'Contract', met: false },
    { key: 'photo', label: 'Photo', met: true },
  ]);
  assert.equal(formatValue(v, 'steps', 'en', { steps: STEPS }), '2/3 · Email ✓ · Contract ○ · Photo ✓', 'a key the config lacks is not shown');
});

test('steps: a list of the keys done; without config, the value\'s own keys', () => {
  assert.equal(formatValue(['contract'], 'steps', 'en', { steps: STEPS }), '1/3 · Email ○ · Contract ✓ · Photo ○');
  assert.equal(formatValue({ a: true, b: false }, 'steps', 'en'), '1/2 · a ✓ · b ○');
  assert.equal(FORMATS.steps.render, 'steps');
});

test('steps: a value that is not steps shows as plain text, never an error; empty is the dash', () => {
  assert.equal(stepsOf('done', { steps: STEPS }), null);
  assert.equal(formatValue('done', 'steps', 'en', { steps: STEPS }), 'done');
  assert.equal(formatValue(3, 'steps', 'en'), '3');
  assert.equal(formatValue(null, 'steps', 'en', { steps: STEPS }), '—');
});

test('pill tone_map: each value its tone; an unknown value or an unknown tone is neutral', () => {
  const tones = { paid: 'success', overdue: 'danger', odd: 'no-such-tone' };
  assert.equal(pillTone('paid', { tones }), 'success');
  assert.equal(pillTone('overdue', { tones }), 'danger');
  assert.equal(pillTone('draft', { tones }), 'neutral', 'a value the map lacks');
  assert.equal(pillTone('odd', { tones }), 'neutral', 'a tone outside the registry');
  assert.equal(pillTone('toString', { tones }), 'neutral', 'only the map\'s own keys');
  assert.equal(pillTone('paid', {}), 'neutral', 'no map');
});

test('tone_map and steps are closed column props', () => {
  const ok = (col: unknown) => BLOCK_PROPS['table@2'].safeParse({ query: 'q.x', columns: [col] }).success;
  assert.ok(ok({ field: 'status', format: 'pill', tone_map: { paid: 'success' } }));
  assert.ok(ok({ field: 'onboarding', format: 'steps', steps: [{ key: 'email', label: { t: 'x.email' }, icon: 'mail' }] }));
  assert.equal(ok({ field: 'onboarding', format: 'steps', steps: [] }), false, 'at least one step');
  assert.equal(ok({ field: 'onboarding', format: 'steps', steps: [{ key: 'email', label: 'Email', colour: 'red' }] }), false, 'a step stays closed');
  assert.equal(ok({ field: 'status', tone_map: { paid: { tone: 'success' } } }), false, 'a tone is a name');
});

test('a column\'s tone_map and steps reach the compiled document, step labels localised', () => {
  const web = core.clients.find((c) => c.id === 'web-1')!;
  const find = (n: any): any => (n?.id === 'invoice_table' ? n : [...(n?.children ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children)].map(find).find(Boolean));
  const { bundle, errors } = bundleFor('brightpath', (f: any) => {
    find(f.pages['page.invoices'].layout).props.columns = [
      { field: 'status', format: 'pill', tone_map: { paid: 'success', overdue: 'danger' } },
      { field: 'payer', format: 'steps', steps: [{ key: 'email', label: { t: 'nav.invoices' }, icon: 'mail' }, { key: 'contract', label: 'Contract' }] },
    ];
  });
  assert.deepEqual(errors, []);
  const doc: any = compileScreen(bundle, { roles: ['finance'], size: 'expanded', client: web, locale: 'en', route: 'page.invoices' }).doc;
  const cols = find(doc.root).props.columns;
  assert.deepEqual(cols[0].tone_map, { paid: 'success', overdue: 'danger' });
  assert.deepEqual(cols[1].steps, [{ key: 'email', label: 'Invoices', icon: 'mail' }, { key: 'contract', label: 'Contract' }]);
});
