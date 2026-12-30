// Page actions from the server's own list: a call's inputs are its route's (`input:` in crates/server/routes.yaml);
// fixtures/core/calls.yaml says what a screen adds. A route with an `input:` and no entry is a call by itself, offered to
// nobody until a tenant lists it and Cedar lets the role.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { parse } from 'yaml';
import { callInputs, callName, compileScreen, ROUTES, validateBundle } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const REMOVE = 'occurrences.participants_remove';
const routes = parse(readFileSync(ROUTES, 'utf8')).routes as any[];

/** What each call asked for when its inputs were written by hand (`!`: required). A form may ask more, never lose one. */
const BEFORE: Record<string, string> = {
  'occurrences.edit': 'scope! date local_time duration_minutes title',
  'occurrences.create': 'site_id! provider_id! beneficiary_id! classroom_id engagement_id title! starts_at! ends_at! kind meeting_type audience max_participants theme_id event_type_id activity_id budget_other delivery_mode programme_id level_ids subject_ids specialty_ids class_name allow_closed_day!',
  'series.create': 'site_id! provider_id! beneficiary_id! period_id! classroom_id engagement_id title! starts_at! duration_minutes! rrule! until_on programme_id level_ids subject_ids specialty_ids class_name',
  'occurrences.add_participant': 'party_id! role!',
  'signups.approve': 'actor_id!',
  'pairs.extend': 'until_on!',
  'pairs.extend_many': 'ids! until_on!',
  'onboarding.step': '',
  'onboarding.step_many': 'ids!',
  'pairs.plan_session': 'title starts_at! ends_at!',
  'matching.propose': 'matcher! site_id title! service_type_id! delivery_mode! beneficiary_id! provider_id weekday! start_minute! end_minute! starts_on!',
  'matching.accept': 'matcher!',
  'occurrences.join': '',
  'content.link': '',
  'content.offered': '',
  'occurrences.board': '',
  'occurrences.assignment': '',
  'occurrences.board_stroke': '',
  'occurrences.board_clear': '',
  'occurrences.board_drawer': 'party_id',
  'occurrences.hand': 'party_id',
  'occurrences.watch': '',
  'occurrences.guest_links': '',
  'occurrences.guest_link_make': '',
  'occurrences.guest_link_revoke': '',
  'occurrences.rating': 'stars',
  'occurrences.assistant': 'messages',
  'occurrences.chat': '',
  'occurrences.chat_send': 'body!',
  'children.add': 'entity! kind! first_name! last_name! birth_date gender site_id level_id establishment_id email phone address_line postal_code city',
  'bookings.book': '',
  'bookings.cancel': '',
  'bookings.attendance': 'party_id! attended!',
};

test('no call written by hand lost an input, its order or what it requires', () => {
  for (const [id, inputs] of Object.entries(BEFORE))
    assert.equal(core.calls[id]?.input.map((i) => i.name + (i.required ? '!' : '')).join(' '), inputs, `A CALL ASKS SOMETHING ELSE THAN BEFORE: ${id}`);
});

test('every write the routes manifest gives an input is a call, with the inputs of its route', () => {
  const by = new Map(Object.values(core.calls).map((c) => [`${c.method} ${c.path}`, c]));
  for (const r of routes.filter((x) => x.method !== 'GET' && x.input)) {
    const c = by.get(`${r.method} ${r.path}`);
    assert.ok(c?.declared, `A ROUTE WITH AN INPUT IS NO CALL: ${r.path}`);
    if (c.generated) assert.deepEqual(c.input.map((i) => [i.name, i.required === true]), r.input.map((i: any) => [i.name, i.required === true]), r.path);
    else for (const i of c.input) assert.ok(r.input.some((x: any) => x.name === i.name), `${r.path}: ${i.name}`);
  }
  assert.deepEqual(core.calls[REMOVE], { method: 'POST', path: '/v1/occurrences/{id}/participants/remove', input: [{ name: 'party_id', type: 'ref', required: true }], at: {}, preview: true, action: 'edit', entity: 'occurrence', declared: true, generated: true });
  assert.deepEqual(['/v1/series/{id}/extend', '/v1/period-reports'].map(callName), ['series.extend', 'period_reports.create']);
});

test('a screen may ask for more than the route, never for something else', () => {
  const route = [{ name: 'who', type: 'ref', required: true }, { name: 'kind', type: 'text' }, { name: 'side', type: 'choice', options: ['a', 'b'] }];
  const of = (d: any) => callInputs('x.y', d, route);
  assert.deepEqual(of({}).map((i) => i.name), ['who', 'kind', 'side']);
  assert.deepEqual(of({ input: ['who', { name: 'kind', options: ['k'], required: true }, { name: 'side', options: ['b'], only_if: { kind: ['k'] } }] }), [
    { name: 'who', type: 'ref', required: true },
    { name: 'kind', type: 'choice', required: true, options: ['k'] },
    { name: 'side', type: 'choice', options: ['b'], only_if: { kind: ['k'] } },
  ]);
  for (const [input, why] of [
    [['who', 'other'], /takes no input other/],
    [[{ name: 'who', type: 'text' }], /who is ref in its route/],
    [['who', { name: 'side', options: ['c'] }], /side has an option its route does not take/],
    [[{ name: 'who', required: false }], /requires who/],
    [['kind'], /requires who/],
  ] as const) assert.throws(() => of({ input }), why, `ACCEPTED: ${JSON.stringify(input)}`);
  assert.deepEqual(of({ input: ['kind'], sent: ['who'] }).map((i) => i.name), ['kind'], 'the block sends it itself');
});

test('a call from the manifest is offered to nobody by itself, and never drawn without words', () => {
  const page = (f: any, call: string) => {
    f.pages['page.sessions'].layout.children.push({ type: 'block', id: 'generated', block: 'route-form@1', props: { call, args: { id: 'params.id' } } });
  };
  const doc = (f?: (x: any) => void, role = 'coordinator') => {
    const { bundle } = bundleFor(TENANT, f);
    const client = core.clients.find((c) => c.id === 'web-1')!;
    return compileScreen(bundle, { roles: [role], size: 'expanded', client, locale: 'en', route: 'page.sessions' }).doc as any;
  };
  const listed = (f: any) => { page(f, REMOVE); f.tenant.calls.push(REMOVE); };
  const granted = (f: any) => { listed(f); f.cedar.roles.coordinator.calls.push(REMOVE); };
  assert.equal(doc((f) => { page(f, REMOVE); f.cedar.roles.coordinator.calls.push(REMOVE); }).calls[REMOVE], undefined, 'A CALL THE TENANT DOES NOT LIST IS SENT');
  assert.equal(doc(listed).calls[REMOVE], undefined, 'A CALL CEDAR DOES NOT GRANT IS SENT');
  assert.equal(doc(granted, 'tutor').calls[REMOVE], undefined, 'A CALL GRANTED TO ANOTHER ROLE IS SENT');
  const d = doc(granted);
  assert.equal(d.calls[REMOVE]?.path, '/v1/occurrences/{id}/participants/remove');
  assert.equal(d.strings[`call.${REMOVE}.party_id`], 'Person');
  const wordless = (call: string) => validateBundle(bundleFor(TENANT, (f: any) => { page(f, call); f.tenant.calls.push(call); }).bundle).filter((e) => e.code === 'ui.call.no_words').map((e) => e.params.input);
  assert.deepEqual(wordless(REMOVE), []);
  assert.ok(wordless('occurrences.guests').includes('first_name'), 'A FORM SHOWS THE NAME OF A FIELD INSTEAD OF WORDS');
});
