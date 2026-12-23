// G-UIK-4: the dashboard widget card and section header: its examples are valid nodes, its props closed and bounded.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { BLOCK_PROPS, Node } from '@s4/schema';

const SPIKE = join(import.meta.dirname, '..', '..');
const props = BLOCK_PROPS['widget-card@1'];

test('G-UIK-4: every widget-card example is a valid node with valid props', () => {
  const cases = parse(readFileSync(join(SPIKE, 'web/src/blocks/widget-card/examples.yaml'), 'utf8')).cases;
  assert.ok(cases.length >= 3);
  for (const c of cases) {
    assert.ok(Node.safeParse(c.node).success, `${c.id}: node`);
    assert.ok(props.safeParse(c.node.props).success, `${c.id}: props`);
  }
});

test('G-UIK-4: widget-card props stay closed and bounded', () => {
  const ok = (p: unknown) => props.safeParse(p).success;
  assert.ok(ok({ title: 'A', variant: 'section', count: { query: 'q.learners.list' } }));
  assert.equal(ok({ title: 'A', variant: 'hero' }), false, 'WIDGET: VARIANT IS CLOSED');
  assert.equal(ok({ title: 'A', colour: 'red' }), false, 'WIDGET: NO OTHER PROP');
  assert.equal(ok({ title: 'A', list: { query: 'q.learners.list', title: 'last_name', max: 21 } }), false, 'WIDGET: AT MOST 20 ROWS');
  assert.equal(ok({ title: 'A', list: { query: 'q.learners.list', title: 'last_name', meta: ['a', 'b', 'c', 'd', 'e'] } }), false, 'WIDGET: AT MOST 4 META FIELDS');
  assert.equal(ok({ title: 'A', more: { route: 'page.learners' } }), false, 'WIDGET: A MORE LINK HAS A LABEL');
  assert.equal(ok({ icon: 'users' }), false, 'WIDGET: A TITLE');
});

// rev6 #59 MUST 2: a row's texts come from the entity metadata, as the other record blocks draw them.
test('G-UIK-4: a row draws a state by its label and a timestamp in its format, empty values left out', async () => {
  const { rowTexts } = await import('../../web/src/blocks/widget-card/logic.ts');
  const meta: any = { status_field: 'status', states: [{ value: 'submitted', label: 'Handed in' }], fields: [{ name: 'due_at', type: 'timestamp', options: [] }, { name: 'status', type: 'text', options: [] }, { name: 'note', type: 'text', options: [] }] };
  const t = rowTexts({ status: 'submitted', due_at: '2026-12-22T17:00:00Z', note: '' }, { title: 'status', meta: ['due_at', 'note'] }, meta, 'en', {});
  assert.equal(t.title, 'Handed in', 'WIDGET: A STATE BY ITS LABEL');
  assert.ok(!t.meta.includes('T17:00'), `WIDGET: NOT THE ISO TEXT (${t.meta})`);
  assert.ok(!t.meta.endsWith(' · '), 'WIDGET: EMPTY META LEFT OUT');
});
