// G-PCL-16: a drawer's blocks word values as the list that opens it (its `option_labels`). The opener is the page's
// list whose row link or create link sets the drawer's argument; a link inside another drawer leads back to that
// drawer's own opener.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { openerWording, relabelMeta, type EntityMeta } from '@s4/runtime';

const LABELS = { mode: { remote: 'Online' } };
const list = (props: object) => ({ type: 'block', id: 'list', block: 'table@2', props: { query: 'q.learners.list', ...props }, actions: [] });
const drawer = (id: string, openOn: string, children: unknown[]) => ({ type: 'region', id, label: id, drawer: { open_on: openOn, close: { route: 'page.learners' } }, children });
const detail = (actions: unknown[] = []) => ({ type: 'block', id: 'detail', block: 'detail@1', props: { query: 'q.learner.one', args: { id: 'params.id' } }, actions });
const page = (...children: unknown[]) => ({ type: 'stack', id: 'root', children });

test('G-PCL-16: the list whose row link sets the drawer argument words the drawer', () => {
  const root = page(list({ row_action: { route: 'page.learners', args: { id: 'row.id' } }, option_labels: LABELS }), drawer('record', 'id', [detail()]));
  assert.deepEqual(openerWording(root, 'id'), { queries: ['q.learners.list'], labels: LABELS });
});

test('G-PCL-16: the create link opens its drawer worded by the same list', () => {
  const root = page(list({ create: { route: 'page.learners', args: { new: '"1"' } }, option_labels: LABELS }), drawer('creator', 'new', []));
  assert.deepEqual(openerWording(root, 'new')?.labels, LABELS);
});

test('G-PCL-16: a drawer opened from inside another drawer takes the first drawer\'s opener', () => {
  const edit = { route: 'page.learners', args: { edit: 'params.id' } };
  const root = page(
    list({ row_action: { route: 'page.learners', args: { id: 'row.id' } }, option_labels: LABELS }),
    drawer('record', 'id', [detail([edit])]),
    drawer('editor', 'edit', []),
  );
  assert.deepEqual(openerWording(root, 'edit')?.labels, LABELS);
});

test('G-PCL-16: no wording when the opener words nothing, nothing opens the drawer, or the links loop', () => {
  assert.equal(openerWording(page(list({ row_action: { args: { id: 'row.id' } } }), drawer('record', 'id', [])), 'id'), undefined);
  assert.equal(openerWording(page(list({ option_labels: LABELS }), drawer('record', 'id', [])), 'id'), undefined);
  // two drawers each opened only from the other: no opener, and the search ends
  const a = drawer('a', 'a', [detail([{ args: { b: '1' } }])]);
  const b = drawer('b', 'b', [detail([{ args: { a: '1' } }])]);
  assert.equal(openerWording(page(a, b), 'a'), undefined);
});

test('G-PCL-16: the wording relabels the options the list names, the rest stays', () => {
  const meta = { entity: 'learner', label: 'Learner', fields: [{ name: 'mode', options: [{ value: 'remote', label: 'remote' }, { value: 'in_person', label: 'in_person' }] }], states: [], status_field: null } as unknown as EntityMeta;
  const worded = relabelMeta(meta, openerWording(page(list({ row_action: { args: { id: 'row.id' } }, option_labels: LABELS })), 'id')!.labels)!;
  assert.deepEqual(worded.fields[0].options, [{ value: 'remote', label: 'Online' }, { value: 'in_person', label: 'in_person' }]);
});

// rev5 #197 MUST 1: two lists open the same drawer; the drawer is worded only when both word it the same.
const two = (a: object, b: object) =>
  page(
    { ...list({ row_action: { args: { id: 'row.id' } }, ...a }), id: 'a' },
    { ...list({ row_action: { args: { id: 'row.id' } }, ...b }), id: 'b', props: { query: 'q.learners.other', row_action: { args: { id: 'row.id' } }, ...b } },
    drawer('record', 'id', [detail()]),
  );
test('G-PCL-16: TWO LISTS OPEN THE DRAWER, ONE WORDS NOTHING: NO WORDING', () => {
  assert.equal(openerWording(two({ option_labels: LABELS }, {}), 'id'), undefined);
  assert.equal(openerWording(two({}, { option_labels: LABELS }), 'id'), undefined, 'in either order');
});
test('G-PCL-16: TWO LISTS WORD THE DRAWER DIFFERENTLY: NO WORDING', () => {
  assert.equal(openerWording(two({ option_labels: LABELS }, { option_labels: { mode: { remote: 'Video' } } }), 'id'), undefined);
});
test('G-PCL-16: TWO LISTS WORD THE DRAWER THE SAME: THEIR WORDING', () => {
  assert.deepEqual(openerWording(two({ option_labels: LABELS }, { option_labels: { mode: { remote: 'Online' } } }), 'id'), { queries: ['q.learners.list', 'q.learners.other'], labels: LABELS });
});
