// onboarding@1 (ADR 032, k-onboarding-ui): a query of kind `onboarding` reads GET /v1/onboarding/{id} in the reader's
// locale, the steps as rows and the dossier's head beside them; the block shows the status and each step done (with
// its date), to do or locked, with the labels the server gave; the validator keeps the block on that kind of query.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement as h } from 'react';
import { BLOCK_PROPS } from '@s4/schema';
import { createRecordsApi, dossierSteps } from '@s4/runtime';
import { PEOPLE_ENTITY } from '../people-fixture.ts';
import { bundleFor } from './helpers.ts';
import { html, recordsCtx, textOf } from './native-render.ts';

const { OnboardingView } = await import('../../native/src/blocks/records/onboarding.tsx');

const QUERY = 'q.person.onboarding';
const DOSSIER = {
  journey: 'guardian', label: 'Guardian onboarding', status: 'pre_registered', status_label: 'Pre-registered',
  steps: [
    { id: 'info_meeting', state: 'completed', done_on: '2026-10-01', by: ['subject', 'staff'], kind: 'meeting', label: 'Information meeting' },
    { id: 'rules', state: 'available', done_on: null, by: ['subject'], kind: 'accept', label: 'Rules accepted' },
    { id: 'validation', state: 'locked', done_on: null, by: ['staff'], kind: 'review', label: 'Validation' },
  ],
};
const tenant = { tenant: 't', commands: [], queries: { [QUERY]: { entity: PEOPLE_ENTITY, kind: 'onboarding' as const, fields: ['id', 'state', 'done_on', 'label'] } } };

async function read(args: Record<string, string>, answer: Response | (() => Response), locale?: string) {
  const sent: string[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (u: string) => (sent.push(String(u)), typeof answer === 'function' ? answer() : answer)) as any;
  try {
    const api = createRecordsApi(tenant, ['manager'], 'http://api.test', 't', { locale });
    return { res: await api.query(QUERY, args), sent };
  } finally {
    globalThis.fetch = real;
  }
}

test('an onboarding query reads the dossier of the page\'s person in the reader\'s locale, only the declared fields', async () => {
  const { res, sent } = await read({ id: 'p1' }, () => new Response(JSON.stringify(DOSSIER)), 'fr');
  assert.deepEqual(sent, ['http://api.test/v1/onboarding/p1?locale=fr']);
  assert.deepEqual(res.dossier, { journey: 'guardian', label: 'Guardian onboarding', status: 'pre_registered', status_label: 'Pre-registered' });
  assert.deepEqual(res.rows.map((r) => [r.id, r.state, r.done_on]), [['info_meeting', 'completed', '2026-10-01'], ['rules', 'available', null], ['validation', 'locked', null]]);
  assert.ok(!('by' in res.rows[0]) && !('kind' in res.rows[0]), 'a field the query does not declare never reaches a block');
});

test('without the person\'s id nothing is asked; a refusal is the server\'s reason', async () => {
  const none = await read({}, () => new Response('{}'));
  assert.deepEqual(none.sent, []);
  assert.deepEqual(none.res.rows, []);
  const hidden = await read({ id: 'p2' }, () => new Response(JSON.stringify({ code: 'record.not_found', params: {} }), { status: 404 }));
  assert.equal(hidden.res.error?.code, 'record.not_found');
  assert.equal(hidden.res.dossier, undefined);
});

test('a step state the client does not know reads as locked, never as done', () => {
  assert.deepEqual(dossierSteps([{ id: 'x', state: 'skipped', can: {} } as any]).map((s) => s.state), ['locked']);
});

test('the native block shows the status, then each step done with its date, to do or locked', () => {
  const node = { id: 'dossier', block: 'onboarding@1', props: { query: QUERY, args: { id: 'param.id' } }, actions: [] };
  assert.ok(BLOCK_PROPS['onboarding@1'].safeParse(node.props).success);
  const data = { res: { rows: DOSSIER.steps.map((s) => ({ ...s, can: {} })), can: {}, dossier: DOSSIER }, loading: false, error: null };
  const strings: Record<string, string> = { 'onboarding.state.available': 'To do', 'onboarding.state.locked': 'Locked' };
  const ctx = recordsCtx({ s: (k: string, f?: string) => strings[k] ?? f ?? k });
  const out = html(h(OnboardingView, { node, ctx, data }));
  const t = textOf(out);
  for (const want of ['Guardian onboarding', 'Pre-registered', '1 of 3 steps completed', 'Information meeting', 'Rules accepted To do', 'Validation Locked'])
    assert.ok(t.includes(want), `${want} in: ${t}`);
  assert.match(t, /Information meeting Completed on \S/, 'a done step shows its date');
  assert.match(out, /aria-current="step"[^>]*data-testid="step-rules"|data-testid="step-rules"[^>]*aria-current="step"/, 'the step to do now is the current one');
});

test('the validator keeps onboarding@1 on an onboarding query, and that query on the route\'s step fields', () => {
  const errs = (m: (f: any) => void) =>
    bundleFor('oakridge-tutoring', (f) => {
      f.tenant.queries[QUERY] = { entity: PEOPLE_ENTITY, kind: 'onboarding', fields: ['id', 'state', 'label'] };
      f.cedar.roles.coordinator.queries = [...f.cedar.roles.coordinator.queries, QUERY];
      f.pages['page.dossier'] = { format: 'ui/1', id: 'page.dossier', route: '/dossier', title: { t: 'onboarding.title' }, layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'dossier', block: 'onboarding@1', props: { query: QUERY, args: { id: 'param.id' } } }] } };
      m(f);
    }).errors.filter((e) => e.code.startsWith('ui.query.'));
  assert.deepEqual(errs(() => {}), []);
  assert.deepEqual(errs((f) => f.tenant.queries[QUERY].fields.push('email')).map((e) => [e.code, e.params.field]), [['ui.query.unknown_field', 'email']]);
  assert.deepEqual(errs((f) => (f.pages['page.dossier'].layout.children[0].props.query = 'q.learners.list')).map((e) => e.code), ['ui.query.wrong_kind']);
});
