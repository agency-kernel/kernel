// bulk-bar@1 (block B3): the selection lives in page state as a list of ids; one action sends one bulk job of
// `{ id }` items (never more than a job carries); a job's results sum up by outcome with each refusal's reason; each
// action is pruned with its command, and the bar with its table or its last action.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buildBundle, compileScreen, loadTenant, validateBundle, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, BULK_MAX_ITEMS, selectionKey, type ScreenDoc } from '@s4/schema';
import { actionItems, bulkTargeted, callAsked, callJob, callValues, leftOutText, fixedValues, itemsOf, pageState, selectionOf, selectionScope, selectionValue, summary, toggle, toggleAll, versionsOf, versionsValue } from '../../web/src/blocks/bulk-bar/logic.ts';
import { bundleFor, core } from './helpers.ts';

test('the selection is page state: a list of ids, anything else none', () => {
  assert.equal(selectionKey('list'), 'selection:list');
  assert.deepEqual(selectionOf({ 'selection:list': '["a","b","a",3,""]' }, 'list'), ['a', 'b']);
  assert.deepEqual(selectionOf({ 'selection:list': 'not json' }, 'list'), []);
  assert.deepEqual(selectionOf({ 'selection:list': '{"a":1}' }, 'list'), []);
  assert.deepEqual(selectionOf(undefined, 'list'), []);
  assert.equal(selectionValue([]), null);
  assert.equal(selectionValue(['a', 'a', 'b']), '["a","b"]');
  assert.deepEqual(toggle(['a'], 'b', true), ['a', 'b']);
  assert.deepEqual(toggle(['a', 'b'], 'a', false), ['b']);
  assert.deepEqual(toggleAll(['x'], ['a', 'b'], true), ['x', 'a', 'b']);
  assert.deepEqual(toggleAll(['x', 'a', 'b'], ['a', 'b'], false), ['x']);
});

test('a table draws its selection column only when a bulk bar targets it; the page box reads all, some or none', () => {
  const bar = { type: 'block', id: 'bar', block: 'bulk-bar@1', props: { targets: ['list'] } };
  const root = { type: 'stack', children: [{ type: 'region', children: [bar] }, { type: 'block', id: 'list', block: 'table@2', props: {} }] };
  assert.equal(bulkTargeted(root, 'list'), true, 'BULK SELECT: A TARGETED TABLE HAS NO COLUMN');
  assert.equal(bulkTargeted(root, 'other'), false, 'BULK SELECT: A COLUMN WITHOUT A BAR');
  assert.equal(bulkTargeted({ ...root, children: [{ ...bar, block: 'filter-bar@1' }] }, 'list'), false);
  assert.equal(pageState(['a', 'b'], ['a', 'b']), 'all');
  assert.equal(pageState(['a', 'x'], ['a', 'b']), 'some');
  assert.equal(pageState(['x'], ['a', 'b']), 'none');
});

test('one action sends `{ id }` items, never more than one job carries', () => {
  assert.deepEqual(itemsOf(['a', 'b']), [{ id: 'a' }, { id: 'b' }]);
  assert.equal(itemsOf(Array.from({ length: BULK_MAX_ITEMS + 1 }, (_, i) => `r${i}`)), null);
  assert.equal(itemsOf(Array.from({ length: BULK_MAX_ITEMS }, (_, i) => `r${i}`))?.length, BULK_MAX_ITEMS);
});

test('a job sums up by outcome, refusals with their reason, the rest pending', () => {
  const s = summary({
    id: 'j', entity: 'e', command: 'c', state: 'running', total: 4, processed: 3,
    results: [
      { item: 0, id: 'a', outcome: 'ok' },
      { item: 1, id: 'b', outcome: 'refused', code: 'lifecycle.not_from', params: { state: 'x' } },
      { item: 2, id: 'c', outcome: 'ok' },
    ],
  });
  assert.deepEqual(s, { ok: 2, refused: [{ id: 'b', code: 'lifecycle.not_from', params: { state: 'x' } }], skipped: [], pending: 1 });
});

const BAR = (actions: string[]) => ({ type: 'block', id: 'bulk', block: 'bulk-bar@1', props: { targets: ['list'], actions: actions.map((command) => ({ command })) } });
const withBar = (actions: string[]) => (f: any) => f.pages['page.learners'].layout.children.unshift(BAR(actions));
const bar = (b: any, roles: string[]) => {
  let out: any;
  walkDoc((compileScreen(b, { roles, size: 'large', client: core.clients[0], locale: 'en', route: 'page.learners' }).doc as ScreenDoc).root, (n) => n.type === 'block' && n.id === 'bulk' && (out = n));
  return out;
};

test('each action goes with its command; the bar with its table and its last action', () => {
  const t = 'oakridge-tutoring';
  const ok = bundleFor(t, withBar(['learner.archive', 'learner.create']));
  assert.deepEqual(ok.errors, []);
  assert.deepEqual(
    bar(ok.bundle, ['manager']).props.actions.map((a: any) => a.command),
    ['learner.archive', 'learner.create'],
  );
  // coordinators may archive but not create
  assert.deepEqual(
    bar(ok.bundle, ['coordinator']).props.actions.map((a: any) => a.command),
    ['learner.archive'],
  );
  // no action left: no bar
  assert.equal(bar(bundleFor(t, withBar(['learner.create'])).bundle, ['coordinator']), undefined);
  // no readable table: no bar
  const noList = bundleFor(t, (f) => (withBar(['learner.archive'])(f), (f.cedar.roles.manager.queries = f.cedar.roles.manager.queries.filter((q: string) => q !== 'q.learners.list')))).bundle;
  assert.equal(bar(noList, ['manager']), undefined);
  assert.ok(!BLOCK_PROPS['bulk-bar@1'].safeParse({ targets: ['list'], actions: [] }).success);
  assert.ok(!BLOCK_PROPS['bulk-bar@1'].safeParse({ targets: ['a', 'b'], actions: [{ command: 'x.y' }] }).success);
});

test('a selection is picked under the search and filters, not the page or sort (rev8 #432 SHOULD 1)', () => {
  const at = selectionScope('ann', '', { level: 'middle', status: '' });
  assert.equal(selectionScope(' ann ', '', { status: '', level: 'middle' }), at, 'an unset filter or a blank does not rescope');
  assert.notEqual(selectionScope('bob', '', { level: 'middle' }), at, 'BULK SELECT: A SEARCH KEEPS THE PICKS');
  assert.notEqual(selectionScope('ann', '', { level: 'high' }), at, 'BULK SELECT: A FILTER KEEPS THE PICKS');
  assert.notEqual(selectionScope('ann', '{"field":"status"}', { level: 'middle' }), at);
});

// G-PCW-40 (k-bulk-action-form): an action asks once and fixes values; a command sends them as every item's inputs,
// an update as every item's fields with the version of the row as it was picked.
test('an action sends what it asked and what it fixes on every item; an update with each row as picked', () => {
  const values = { reason: 'moved', ...fixedValues({ on: { today: true }, kind: 'end' }, '2026-12-26') };
  assert.deepEqual(values, { reason: 'moved', on: '2026-12-26', kind: 'end' }, 'BULK FORM: TODAY IS NOT THE DAY IT RUNS');
  assert.deepEqual(
    actionItems(['a', 'b'], {}, values, {}),
    [{ id: 'a', inputs: values }, { id: 'b', inputs: values }],
    'BULK FORM: A PICKED ROW IS SENT WITHOUT THE ASKED VALUE',
  );
  assert.deepEqual(actionItems(['a'], {}, {}, {}), [{ id: 'a' }]);
  assert.deepEqual(
    actionItems(['a', 'b'], { update: true }, { level: 'high' }, { a: 3, b: 7 }),
    [{ id: 'a', fields: { level: 'high', version: 3 } }, { id: 'b', fields: { level: 'high', version: 7 } }],
    'BULK UPDATE: A ROW IS SENT WITHOUT THE VERSION IT WAS PICKED AT',
  );
  assert.deepEqual(actionItems(['a', 'b'], { update: true }, { level: 'high' }, { a: 3 }), { missing: 'b' }, 'BULK UPDATE: A ROW OF NO KNOWN VERSION IS SENT');
  assert.equal(actionItems(Array.from({ length: BULK_MAX_ITEMS + 1 }, (_, i) => `r${i}`), {}, {}, {}), null);
  // versions are kept for the picked rows only, as last seen
  assert.deepEqual(versionsOf({ 'selection_versions:list': '{"a":2,"b":"x"}' }, 'list'), { a: 2 });
  assert.deepEqual(versionsOf({ 'selection_versions:list': '[1]' }, 'list'), {});
  assert.equal(versionsValue(['a', 'c'], { a: 1, b: 2 }, { a: 4, c: 5 }), '{"a":4,"c":5}', 'BULK UPDATE: A SEEN VERSION IS NOT KEPT');
  assert.equal(versionsValue([], { a: 1 }, {}), null);
});

test('an action asks a command input or a field its update takes, and is a command or an update', () => {
  const t = 'oakridge-tutoring';
  const at = (action: any) => (f: any) => f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'bulk', block: 'bulk-bar@1', props: { targets: ['list'], actions: [action] } });
  const update = { update: true, label: 'Move to a level', ask: [{ field: 'level', required: true }], values: { mode: 'remote' } };
  assert.deepEqual(bundleFor(t, at(update)).errors, []);
  assert.deepEqual(bar(bundleFor(t, at(update)).bundle, ['manager']).props.actions[0].ask, update.ask, 'BULK FORM: THE ASKED FIELDS ARE NOT SENT TO THE CLIENT');
  const codes = (a: any) => bundleFor(t, at(a)).errors.map((e) => `${e.code}:${e.params.field ?? ''}`);
  assert.ok(codes({ ...update, ask: [{ field: 'notes_count' }] }).includes('ui.bulk.not_updatable:notes_count'), 'BULK FORM: AN UPDATE ASKS A FIELD IT CANNOT WRITE');
  assert.ok(codes({ command: 'learner.archive', ask: [{ field: 'reason' }] }).includes('ui.bulk.unknown_input:reason'), 'BULK FORM: A COMMAND ASKS AN INPUT IT DOES NOT DECLARE');
  assert.ok(codes({ command: 'learner.archive', values: { why: 'x' } }).includes('ui.bulk.unknown_input:why'));
  const props = (a: any) => BLOCK_PROPS['bulk-bar@1'].safeParse({ targets: ['list'], actions: [a] }).success;
  assert.ok(!props({ command: 'learner.archive', update: true, label: 'x' }), 'an action is a command or an update');
  assert.ok(!props({ update: true }), 'an update action has a label');
  assert.ok(!props({ ...update, values: { level: 'x' } }), 'a field is asked or fixed, not both');
  assert.ok(props({ command: 'learner.archive', values: { on: { today: true } } }));
});

// G-PCW-53 (k-bulk-onboarding-step): an action posts a module route over the picked rows (`ids`), its path filled from
// `args`; the route judges each row as its single form, and the bar reads its answer as a finished job.
test('a call action posts the picked rows to a route that takes them, and goes with the route', () => {
  const t = 'oakridge-tutoring';
  const validate = { call: 'onboarding.step_many', args: { step: "'validation'" }, label: 'Validate the record' };
  const at = (action: any, calls = ['onboarding.step_many', 'onboarding.step', 'pairs.extend_many']) => (f: any) => {
    // the list reads the kernel's person entity, whose module route the call is
    f.tenant.queries['q.learners.list'] = { entity: 'individual', kind: 'list', fields: ['id', 'first_name', 'last_name'] };
    f.tenant.calls = [...(f.tenant.calls ?? []), ...calls];
    f.cedar.roles.manager.calls = [...f.cedar.roles.manager.calls, ...calls];
    f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'bulk', block: 'bulk-bar@1', props: { targets: ['list'], actions: [action, { command: 'individual.archive' }] } });
  };
  const bulk = (r: { errors: any[] }) => r.errors.filter((e) => e.code.startsWith('ui.bulk.')).map((e) => `${e.code}:${e.params.call ?? e.params.field ?? ''}`);
  const ok = bundleFor(t, at(validate));
  assert.deepEqual(bulk(ok), []);
  assert.deepEqual(bar(ok.bundle, ['manager']).props.actions[0], validate, 'BULK CALL: THE ACTION DOES NOT REACH THE CLIENT');
  assert.ok((bar(ok.bundle, ['coordinator'])?.props.actions ?? []).every((a: any) => !a.call), 'BULK CALL: A READER WHO MAY NOT POST THE ROUTE IS OFFERED IT');
  assert.ok(bulk(bundleFor(t, at({ ...validate, call: 'onboarding.step' }))).includes('ui.bulk.call_without_ids:onboarding.step'), 'BULK CALL: A ROUTE THAT TAKES NO ROWS');
  assert.ok(bulk(bundleFor(t, at({ ...validate, call: 'pairs.extend_many', args: undefined }))).includes('ui.bulk.call_entity_mismatch:pairs.extend_many'), 'BULK CALL: A ROUTE OF ANOTHER ENTITY');
  const props = (a: any) => BLOCK_PROPS['bulk-bar@1'].safeParse({ targets: ['list'], actions: [a] }).success;
  assert.ok(!props({ ...validate, label: undefined }), 'a call action has a label');
  assert.ok(!props({ ...validate, command: 'individual.archive' }), 'an action is one of a command, an update or a call');
  assert.ok(!props({ command: 'individual.archive', args: { step: 'x' } }), 'only a call takes args');
});

test('a call action asks a value typed from the call\'s own input: a last day is a date field (G-PCW-66)', () => {
  const s = (k: string, text: string) => core.i18n.en[k] ?? text;
  const many = core.calls['pairs.extend_many'];
  const until = callAsked(many.input.find((i) => i.name === 'until_on'), 'pairs.extend_many', s);
  assert.equal(until.type, 'date', 'A CALL\'S DAY IS ASKED AS A TEXT');
  assert.equal(until.required, true, 'A DAY THE CALL REQUIRES IS ASKED AS OPTIONAL');
  // a choice offers the call's own options, each worded as the route form words it
  const choice = callAsked({ name: 'scope', type: 'choice', options: ['this', 'all'] }, 'occurrences.edit', (k, text) => ({ 'call.occurrences.edit.scope.all': 'Every session' })[k] ?? text);
  assert.deepEqual([choice.type, choice.options], ['choice', [{ value: 'this', label: 'this' }, { value: 'all', label: 'Every session' }]]);
  // a yes/no is a box always answered: a required one untouched is sent as no, an optional one untouched left out
  const yes = callAsked({ name: 'ok', type: 'bool', required: true }, 'x.y', s);
  assert.deepEqual([yes.type, yes.required, yes.start], ['bool', false, false]);
  const maybe = callAsked({ name: 'ok', type: 'bool' }, 'x.y', s);
  assert.deepEqual(callValues([{ field: 'ok', ...yes }], {}), { ok: false }, 'AN UNTOUCHED REQUIRED YES/NO IS NOT SENT AS NO');
  assert.deepEqual(callValues([{ field: 'ok', ...yes }], { ok: true }), { ok: true });
  assert.deepEqual(callValues([{ field: 'ok', ...maybe }], {}), {});
  // an input the call does not take is a text the page may still require
  assert.deepEqual(callAsked(undefined, 'pairs.extend_many', s), { type: 'text', required: false, options: [] });
});

test('a bulk call asks only what the bar draws and sends as typed: a text, a day, a choice or a yes/no (G-PCW-66)', () => {
  const t = 'oakridge-tutoring';
  const with_ = (input: any[], ask: string | Record<string, unknown>) => (f: any) => {
    f.tenant.queries['q.learners.list'] = { entity: 'individual', kind: 'list', fields: ['id', 'first_name', 'last_name'] };
    f.tenant.calls = [...(f.tenant.calls ?? []), 'onboarding.step_many'];
    f.cedar.roles.manager.calls = [...f.cedar.roles.manager.calls, 'onboarding.step_many'];
    f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'bulk', block: 'bulk-bar@1', props: { targets: ['list'], actions: [{ call: 'onboarding.step_many', args: { step: "'validation'" }, label: 'Go', ask: [typeof ask === 'string' ? { field: ask } : ask] }] } });
  };
  const codes = (input: any[], ask: string | Record<string, unknown>) => {
    const calls = structuredClone(core.calls);
    calls['onboarding.step_many'].input = [...calls['onboarding.step_many'].input, ...input];
    const files = structuredClone(loadTenant(t));
    with_(input, ask)(files);
    const { bundle, errors } = buildBundle({ ...core, calls }, files);
    return [...errors, ...validateBundle(bundle)].filter((e) => e.code.startsWith('ui.bulk.')).map((e) => `${e.code}:${e.params.field ?? ''}`);
  };
  for (const type of ['text', 'date', 'choice', 'bool']) assert.deepEqual(codes([{ name: 'v', type }], 'v'), [], type);
  for (const i of [{ name: 'v', type: 'int' }, { name: 'v', type: 'time' }, { name: 'v', type: 'list' }, { name: 'v', type: 'ref' }, { name: 'v', type: 'text', under: 'fields' }, { name: 'v', type: 'int', widget: 'minutes' }])
    assert.deepEqual(codes([i], 'v'), ['ui.bulk.call_input_not_asked:v'], `A BULK CALL ASKS WHAT THE BAR CANNOT SEND AS TYPED: ${JSON.stringify(i)}`);
  // over several lines is a text's only, for a call's ask as for a command's (rev8 #399)
  assert.deepEqual(codes([{ name: 'v', type: 'text' }], { field: 'v', multiline: true }), []);
  for (const type of ['date', 'choice', 'bool'])
    assert.deepEqual(codes([{ name: 'v', type }], { field: 'v', multiline: true }), ['ui.bulk.multiline_not_text:v'], `A BULK CALL ASKS A ${type} OVER SEVERAL LINES`);
});

test('a call answer reads as a finished job, each row as the route answered it', () => {
  const body = { results: [{ item: 0, id: 'a', outcome: 'ok', status: 'active' }, { item: 1, id: 'b', outcome: 'refused', code: 'onboarding.step_done', params: {} }, { item: 2, id: 'c', outcome: 'weird' }] };
  const s = summary(callJob(['a', 'b', 'c'], 'onboarding.step_many', body));
  assert.deepEqual(s, { ok: 1, refused: [{ id: 'b', code: 'onboarding.step_done', params: {} }], skipped: [], pending: 1 }, 'BULK CALL: A ROW THE ROUTE DID NOT JUDGE READS AS DONE');
  assert.deepEqual(summary(callJob(['a'], 'x', null)), { ok: 0, refused: [], skipped: [], pending: 1 });
});

// G-PCW-33: a pair run on with dates left out (their slot taken) is done, and says which
test('a call answer keeps the dates an ok row left out, and no refusal is made of them', () => {
  const body = { results: [{ item: 0, id: 'a', outcome: 'ok', blocked: [{ series_id: 's', starts_at: '2027-03-04T09:00:00Z', code: 'occurrence.conflict' }] }, { item: 1, id: 'b', outcome: 'ok', blocked: [] }] };
  const s = summary(callJob(['a', 'b'], 'pairs.extend_many', body));
  assert.deepEqual(s.skipped, [{ id: 'a', at: ['2027-03-04T09:00:00Z'] }], 'BULK EXTEND: THE DATES LEFT OUT ARE DROPPED');
  assert.equal(s.ok, 2, 'A DATE LEFT OUT READS AS A REFUSAL');
  assert.deepEqual(s.refused, []);
});

// G-PCW-50 (k-bulk-picker): a reference is asked with the form's ref-picker of its target, never a text box; an ask
// whose picker the reader may not search denies its action.
test('an asked reference takes a picker of its target, and goes with it', () => {
  const t = 'oakridge-tutoring';
  const at = (action: any, more?: (f: any) => void) => (f: any) => (f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'bulk', block: 'bulk-bar@1', props: { targets: ['list'], actions: [action, { command: 'learner.archive' }] } }), more?.(f));
  const move = (x: object) => ({ update: true, label: 'Move to a site', ask: [{ field: 'site_id', required: true, ...x }] });
  const picked = move({ picker: { query: 'q.org_units.list' } });
  assert.deepEqual(bundleFor(t, at(picked)).errors, []);
  assert.deepEqual(bar(bundleFor(t, at(picked)).bundle, ['manager']).props.actions[0].ask[0].picker, { query: 'q.org_units.list' }, 'the picker reaches the client');
  const codes = (a: any) => bundleFor(t, at(a)).errors.map((e) => `${e.code}:${e.params.field ?? ''}`);
  assert.ok(codes(move({})).includes('ui.bulk.ref_needs_picker:site_id'), 'BULK PICKER: A REFERENCE IS ASKED AS A TEXT BOX');
  assert.ok(codes(move({ picker: { query: 'q.learners.list' } })).includes('ui.bulk.picker_wrong_query:site_id'), 'BULK PICKER: A PICKER OF ANOTHER ENTITY');
  assert.ok(codes({ update: true, label: 'Level', ask: [{ field: 'level', picker: { query: 'q.org_units.list' } }] }).includes('ui.bulk.picker_not_a_ref:level'), 'BULK PICKER: A PICKER ON A PLAIN VALUE');
  assert.ok(codes(move({ multiline: true })).includes('ui.bulk.multiline_not_text:site_id'), 'BULK PICKER: MULTILINE ON A NON-TEXT');
  assert.deepEqual(codes({ update: true, label: 'Level', ask: [{ field: 'level', multiline: true }] }), []);
  assert.ok(!BLOCK_PROPS['bulk-bar@1'].safeParse({ targets: ['list'], actions: [move({ picker: { query: 'q.org_units.list' }, multiline: true })] }).success, 'picked or written, not both');
  assert.deepEqual(bar(bundleFor(t, at(picked)).bundle, ['coordinator']).props.actions.map((a: any) => a.command ?? 'update'), ['update', 'learner.archive']);
  // the reader may not search the picker's query: the action goes (not only the ask: its other asks would stay),
  // the others stay
  const two = { ...picked, ask: [{ field: 'level' }, ...picked.ask] };
  const blind = bundleFor(t, at(two, (f) => (f.cedar.roles.coordinator.queries = f.cedar.roles.coordinator.queries.filter((q: string) => q !== 'q.org_units.list')))).bundle;
  assert.deepEqual(bar(blind, ['coordinator'])?.props.actions.map((a: any) => a.command ?? 'update'), ['learner.archive'], 'BULK PICKER: AN ACTION STAYS WITHOUT ITS PICKER');
});

test('a command input written to a reference field is a reference of that field\'s target', () => {
  const refs = (core as any).records.engagement.commands.end_pair.refs;
  assert.equal(refs.end_reason_id, 'option_value', 'BULK PICKER: AN INPUT OF A REFERENCE IS NOT ONE');
  assert.equal(refs.detail, undefined);
});

test('G-PCW-33: the dates left out show as the tenant shows a time, an entry with no date not at all', () => {
  const s = (_k: string, d: string) => d;
  assert.match(leftOutText(['2027-03-04T09:00:00Z'], 'en', { zone: 'Europe/Paris' }, s), /10:00/, 'BULK EXTEND: THE TENANT\'S TIME IS NOT READ');
  const job = callJob(['a'], 'x', { results: [{ item: 0, id: 'a', outcome: 'ok', blocked: [null, {}, { starts_at: '' }] }] });
  assert.deepEqual(summary(job).skipped, [], 'A LEFT-OUT ENTRY WITH NO DATE IS SHOWN');
});
