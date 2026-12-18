// G43: the native records blocks ask what the shared live hook (`useBinding`, web) asks: the block's fixed args, its
// list controls, then the page record's narrowing (`filter_from`, G81) that no control replaces; and nothing while the
// narrowing value is empty. Before, native built its own args without the narrowing, so a block narrowed to the page
// record (a session's report sections, a person's sessions) listed every row on a phone.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { bindingArgs } from '@s4/runtime/host';
import { recordsCtx } from './native-render.ts';

const { recordsRequest } = await import('../../native/src/blocks/kit.tsx');

const props = { query: 'q.report_sections.list', args: { 'f.status': '"draft"' }, filter_from: { occurrence_id: 'section.occurrence_id' } };
const ctx = (section: unknown, over: Record<string, unknown> = {}) => recordsCtx({ scope: { params: { id: 's1' }, section }, ...over });

test('native narrows a list by the page record, as the shared live hook does', () => {
  const c = ctx({ occurrence_id: 'occ-7' });
  assert.deepEqual(recordsRequest(props, c, {}), { q: 'q.report_sections.list', args: { 'f.status': 'draft', 'f.occurrence_id': 'occ-7' } }, 'the record value narrows the native list');
  // a control asking another record still gets the page record's, the fixed args stay: the same args as the web hook
  const extra = { 'f.occurrence_id': 'occ-other', q: 'x' };
  assert.deepEqual(recordsRequest(props, c, extra)?.args, bindingArgs(props, c, extra), 'native and web ask the same args');
  assert.equal(recordsRequest(props, c, extra)?.args['f.occurrence_id'], 'occ-7');
});

test('native asks nothing while the narrowing value is empty, never the list unfiltered', () => {
  for (const section of [undefined, {}, { occurrence_id: '' }, { occurrence_id: null }])
    assert.equal(recordsRequest(props, ctx(section), {}), null, `no query while the record value is ${JSON.stringify(section)}`);
});

test('a picker query, a page data entry and the mock door', () => {
  // a query given to the hook is another list: only its controls, never the block's args or narrowing
  assert.deepEqual(recordsRequest(props, ctx(undefined), { q: 'ann' }, 'q.people.pick'), { q: 'q.people.pick', args: { q: 'ann' } });
  assert.equal(recordsRequest({ source: 'section', query: 'q.x' }, ctx({})), null, 'a page data entry is read from the page, not asked');
  assert.equal(recordsRequest(props, ctx({ occurrence_id: 'occ-7' }, { api: { kind: 'mock', query: () => ({ rows: [], can: {} }) } })), null, 'the mock door is not asked here');
  assert.equal(recordsRequest({ args: {} }, ctx({})), null, 'no query, nothing asked');
});
