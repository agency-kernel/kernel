// Native route form (route-form@1, lane KN-3): the series edit on the sessions page of a fixture tenant, as compiled
// for a coordinator, drawn from its state through react-native-web: the inputs the route takes (the day only for
// "this session"), each refusal at the input it names or above the form, the server's preview summary and clashes
// (visible ones linked, a count of the rest), and the saved notice.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement as h } from 'react';
import { compileScreen } from '@s4/compiler';
import { BLOCK_PROPS } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';
import { html, recordsCtx, textOf } from './native-render.ts';

const { RouteFormView, answerOf, routeForm } = await import('../../native/src/blocks/records/route-form.tsx');

const client = core.clients.find((c) => c.id === 'native-1.4')!;
const doc = compileScreen(bundleFor('oakridge-tutoring').bundle, { roles: ['coordinator'], size: 'compact', client, locale: 'en', route: 'page.sessions' }).doc as any;
const find = (v: any): any => {
  if (Array.isArray(v)) return v.map(find).find(Boolean);
  if (!v || typeof v !== 'object') return undefined;
  if (v.type === 'block' && v.block === 'route-form@1') return v;
  return Object.values(v).map(find).find(Boolean);
};
const node = find(doc.root);
const decl = doc.calls?.['occurrences.edit'];
const ctx = recordsCtx({ doc: { ...doc, strings: { ...doc.strings } }, s: (k: string, f?: string) => doc.strings?.[k] ?? f ?? k, scope: { params: { edit: 'o1' } } });
const idle = { state: 'idle', answer: null } as const;
const draw = (over: Record<string, unknown> = {}) => html(h(RouteFormView, { node, ctx, decl, values: { scope: 'this' }, set() {}, submit() {}, saving: false, preview: idle, answered: null, ...over } as any));

test('native-1.4 receives the series edit: the block, its route and its labels', () => {
  assert.ok(node, 'the route form reaches the native client');
  assert.ok(BLOCK_PROPS['route-form@1'].safeParse(node.props).success);
  assert.equal(decl.path, '/v1/occurrences/{id}/edit');
});

test('the inputs the route takes, with platform labels; the day only for this session', () => {
  const out = draw();
  const t = textOf(out);
  for (const s of ['Apply to', 'This session only', 'This and the following sessions', 'Every session of the series', 'Move to the day', 'Start time', 'Duration (minutes)', 'Title']) assert.ok(t.includes(s), s);
  assert.match(out, /role="radiogroup"/);
  assert.match(out, /aria-checked="true"[^>]*aria-label="This session only"|aria-label="This session only"[^>]*aria-checked="true"/);
  assert.doesNotMatch(textOf(draw({ values: { scope: 'all' } })), /Move to the day/, 'no day for the whole series');
  assert.doesNotMatch(out, /role="alert"/, 'nothing refused yet');
});

test('a refusal shows at the input it names, the route\'s `at` for its code, else above the form', () => {
  const refused = { state: 'refused', answer: { ok: false, errors: [{ code: 'occurrence.closed_day', params: {} }, { code: 'access.denied', params: {} }] } };
  const out = draw({ preview: refused });
  assert.match(out, /data-testid="ff-error-date"/, 'the closed day at the day');
  assert.match(out, /data-testid="form-error"[^]*This cannot be shown right now\./, 'the rest above the form, in words');
  assert.doesNotMatch(out, /access\.denied/, 'never the code');
  // the same refusal while the day is not shown goes above the form
  const wide = draw({ values: { scope: 'all' }, preview: refused });
  assert.doesNotMatch(wide, /ff-error-date/);
});

test('a preview shows how many it changes and the clashes: visible ones linked, the rest counted', () => {
  const answer = { ok: true, body: { items: [{ starts_at: '2026-12-10T15:00:00Z' }, { starts_at: '2026-12-17T15:00:00Z' }], conflicts: [{ id: 'c1', on: ['provider_id'], starts_at: '2026-12-10T15:00:00Z', ends_at: '2026-12-10T16:00:00Z' }], hidden: 2 } };
  const out = draw({ preview: { state: 'ok', answer } });
  const t = textOf(out);
  assert.ok(t.includes('Sessions it changes: 2'), t);
  assert.match(out, /data-testid="route-form-conflicts"/);
  assert.match(out, /data-testid="conflict-c1"/);
  assert.ok(t.includes('2 more you cannot see.'), t);
  assert.ok(!t.includes('Sessions changed'), 'not saved yet');
});

test('after a submit the saved notice replaces the preview summary', () => {
  const previewed = { state: 'ok', answer: { ok: true, body: { items: [{ starts_at: '2026-12-10T15:00:00Z' }] } } };
  const out = draw({ answered: { ok: true, body: { items: [{}, {}, {}] } }, preview: previewed });
  assert.ok(textOf(out).includes('Sessions changed: 3.'));
  assert.doesNotMatch(out, /route-form-summary/);
  assert.match(draw({ saving: true }), /aria-disabled="true"/, 'saving: the button waits');
});

test('a submit that never reaches the server leaves "saving" and says so in words, never its code', async () => {
  // the records API rejects when the request fails (a dropped network); the form gets a refusal it can word
  const api = { call: () => Promise.reject(new TypeError('fetch failed')) };
  const answer = await answerOf(() => api.call());
  assert.deepEqual(answer, { ok: false, errors: [{ code: 'network.unreachable', params: {} }] });
  const out = draw({ answered: answer, saving: false });
  const t = textOf(out);
  assert.ok(t.includes('The server cannot be reached. Try again.'), t);
  assert.ok(!t.includes('network.unreachable'), 'no raw code');
  assert.doesNotMatch(out, /aria-disabled="true"/, 'the button works again');
  // the same for a refused preview
  assert.ok(!textOf(draw({ preview: { state: 'refused', answer } })).includes('network.unreachable'));
  // an answer that arrives is passed through as it is
  assert.deepEqual(await answerOf(async () => ({ ok: true, body: { items: [] } })), { ok: true, body: { items: [] } });
});

test('route-form@2 (G56): an input the page fixes is never shown, and only_if reads it', () => {
  assert.ok(BLOCK_PROPS['route-form@2'].safeParse({ ...node.props, values: { scope: "'all'" } }).success);
  const fixed = { ...node, block: 'route-form@2', props: { ...node.props, values: { scope: "'all'" } } };
  const t = textOf(draw({ node: fixed, values: {} }));
  assert.doesNotMatch(t, /Apply to/, 'native route-form@2 never shows an input the page fixes');
  assert.doesNotMatch(t, /Move to the day/, 'the fixed scope (all) hides the day, as only_if says');
  assert.ok(t.includes('Start time'), t);
});

test('route-form@2 (G56): native sends the inputs the page fixes, with every preview and write', () => {
  const p = { ...node.props, values: { scope: "'all'" } };
  const typed = { title: 'Maths', start_time: '16:00' };
  const f = routeForm(decl, p, typed, ctx.scope);
  assert.equal(f.body.scope, 'all', 'native route-form@2 sends the input the page fixes');
  assert.equal(f.body.title, 'Maths');
  assert.ok(!f.shown.some((i: any) => i.name === 'scope'));
  // a typed value never overrides a fixed one; route-form@1 fixes nothing
  assert.equal(routeForm(decl, p, { ...typed, scope: 'this' }, ctx.scope).body.scope, 'all');
  assert.equal(routeForm(decl, node.props, { scope: 'this' }, ctx.scope).body.scope, 'this');
});
