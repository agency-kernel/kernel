// bulk-bar@1 (block B3): the selection lives in page state as a list of ids; one action sends one bulk job of
// `{ id }` items (never more than a job carries); a job's results sum up by outcome with each refusal's reason; each
// action is pruned with its command, and the bar with its table or its last action.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, BULK_MAX_ITEMS, selectionKey, type ScreenDoc } from '@s4/schema';
import { bulkTargeted, itemsOf, pageState, selectionOf, selectionScope, selectionValue, summary, toggle, toggleAll } from '../../web/src/blocks/bulk-bar/logic.ts';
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
  assert.deepEqual(s, { ok: 2, refused: [{ id: 'b', code: 'lifecycle.not_from', params: { state: 'x' } }], pending: 1 });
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
