// k-bulk-bar-polish: G-PCW-52, each action of a bulk bar its own key (two updates, or one command with other values,
// never share one); G-PCW-49, a filter-panel text widget's hint says what its operator does; G-PCW-51, an action's
// `show_if` is read for each picked row: the rows it does not hold for are left out and named, the rest run.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { celBool } from '@s4/runtime';
import { actionKeys, bulkRowRules, concerned, rowsValue } from '../../web/src/blocks/bulk-bar/logic.ts';
import { bundleFor } from './helpers.ts';
import { textHint } from '../../web/src/blocks/filter-panel/logic.ts';

test('G-PCW-52: one key per action of a bar; a bar of distinct actions keeps its keys', () => {
  assert.deepEqual(actionKeys([{ command: 'occurrence.cancel' }, { update: true }]), ['occurrence.cancel', 'update']);
  const keys = actionKeys([{ update: true }, { update: true }, { command: 'x.y' }, { command: 'x.y' }, { update: true }]);
  assert.equal(new Set(keys).size, keys.length, 'G-PCW-52: ONE KEY PER ACTION');
  assert.deepEqual(keys, ['update', 'update#2', 'x.y', 'x.y#2', 'update#3']);
});

test('G-PCW-49: the hint follows the text widget’s operator', () => {
  assert.deepEqual(textHint(undefined), ['filter.panel.text', 'Contains…']);
  assert.deepEqual(textHint('contains'), ['filter.panel.text', 'Contains…']);
  assert.deepEqual(textHint('eq'), ['filter.panel.text_exact', 'Equal to…'], 'G-PCW-49: AN EXACT MATCH SAYS EXACT');
});

test('G-PCW-51: an action leaves out, named, the picked rows its show_if does not hold for', () => {
  const rows = { a: { row: { level: 'middle' }, name: 'Adams' }, b: { row: { level: 'high' }, name: 'Brown' } };
  const holds = (expr: string, row: Record<string, unknown>) => celBool(expr, { row });
  const a = { show_if: "row.level != 'high'" };
  assert.deepEqual(concerned(a, ['a', 'b'], rows, holds), { run: ['a'], left: [{ id: 'b', name: 'Brown' }] }, 'G-PCW-51: A ROW THE RULE DOES NOT HOLD FOR IS LEFT OUT');
  assert.deepEqual(concerned(a, ['b'], rows, holds).run, [], 'none passing: nothing runs');
  assert.deepEqual(concerned({}, ['a', 'b'], rows, holds), { run: ['a', 'b'], left: [] }, 'no rule: every picked row');
  // a row whose rule was never read is not sent
  assert.deepEqual(concerned(a, ['a', 'z'], rows, holds), { run: ['a'], left: [{ id: 'z', name: 'z' }] }, 'G-PCW-51: A ROW WITH NO SNAPSHOT IS LEFT OUT');
});

test('G-PCW-51: the picked rows are kept as seen, across pages, only while an action reads them', () => {
  const kept = { a: { row: { level: 'x' }, name: 'A' } };
  const seen = { b: { row: { level: 'y' }, name: 'B' }, c: { row: {}, name: 'C' } };
  assert.deepEqual(JSON.parse(rowsValue(['a', 'b'], kept, seen)!), { a: kept.a, b: seen.b });
  assert.equal(rowsValue([], kept, seen), null);
  const bar = (actions: any[]) => ({ type: 'block', block: 'bulk-bar@1', props: { targets: ['list'], actions } });
  assert.equal(bulkRowRules({ children: [bar([{ update: true }])] }, 'list'), false, 'no rule: no row kept');
  assert.equal(bulkRowRules({ children: [bar([{ update: true, show_if: 'row.x' }])] }, 'list'), true, 'G-PCW-51: A RULE KEEPS THE ROWS');
  assert.equal(bulkRowRules({ children: [bar([{ update: true, show_if: 'row.x' }])] }, 'other'), false);
});

test('G-PCW-51: an action’s show_if is CEL, checked as a row action’s', () => {
  const errs = bundleFor('oakridge-tutoring', (f: any) => {
    f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'bar', block: 'bulk-bar@1', props: { targets: ['list'], actions: [{ update: true, label: 'High', values: { level: 'high' }, show_if: 'row.level !=' }] } });
  }).errors;
  assert.ok(errs.some((e) => /cel/.test(e.code) && JSON.stringify(e.params).includes('bar')), 'G-PCW-51: A BROKEN RULE IS REFUSED');
  const ok = bundleFor('oakridge-tutoring', (f: any) => {
    f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'bar', block: 'bulk-bar@1', props: { targets: ['list'], actions: [{ update: true, label: 'High', values: { level: 'high' }, show_if: "row.level != 'high'" }] } });
  }).errors;
  assert.deepEqual(ok, []);
});
