// G-PCC-LAZY-PICKERS: a query that several pickers (or command inputs) name counts once against a page's lazy query
// budget, as a drawer form's sources already do; two different queries still count two, and the limit itself is
// unchanged. A picker on a form of the page itself stays in the lazy budget (it searches on interaction).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { pageQueries } from '@s4/compiler';

const picker = (field: string, query: string) => ({ field, picker: { query } });
const form = (fields: unknown[]) => ({ type: 'block', id: 'f', block: 'form@2', props: { entity: 'learner', layout: [{ fields }] }, actions: [] });
const page = (...children: unknown[]) => ({ id: 'page.x', layout: { type: 'stack', id: 'root', children } });

test('G-PCC-LAZY-PICKERS: two pickers on one query count once', () => {
  assert.deepEqual(pageQueries(page(form([picker('a', 'q.people'), picker('b', 'q.people')]))), { page: 0, lazy: 1 });
});

test('G-PCC-LAZY-PICKERS: two pickers on two queries count two', () => {
  assert.deepEqual(pageQueries(page(form([picker('a', 'q.people'), picker('b', 'q.groups')]))), { page: 0, lazy: 2 });
});

test('G-PCC-LAZY-PICKERS: pickers on one query in different forms of the page count once', () => {
  assert.equal(pageQueries(page(form([picker('a', 'q.people')]), form([picker('b', 'q.people')]))).lazy, 1);
});

test('G-PCC-LAZY-PICKERS: a command input on the same query as a picker counts with it', () => {
  const list = { type: 'block', id: 'l', block: 'table@2', props: { query: 'q.list', row_actions: [{ command: 'x.assign', input: { field: 'g', query: 'q.people' } }] }, actions: [] };
  assert.deepEqual(pageQueries(page(list, form([picker('a', 'q.people')]))), { page: 1, lazy: 1 });
});

test('G-PCC-LAZY-PICKERS: a page-level form\'s picker stays in the lazy budget, not the page-load one', () => {
  const data = { data: { rows: { query: 'q.list' } } };
  const p = { ...page(form([picker('a', 'q.people')])), ...data };
  assert.deepEqual(pageQueries(p), { page: 1, lazy: 1 });
});
