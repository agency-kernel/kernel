// G48: a list card draws its fields as the table draws them: the column's format, else a date as a date and a
// timestamp as a date and time, never the raw ISO text.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cardBadgeFormat, cardFieldFormat, type EntityMeta } from '@s4/runtime';

const meta = { fields: [{ name: 'birth_date', type: 'date' }, { name: 'created_at', type: 'timestamp' }, { name: 'name', type: 'text' }] } as unknown as EntityMeta;

test('G48: the column that shows a field gives its format on a card', () => {
  assert.equal(cardFieldFormat('created_at', [{ field: 'created_at', format: 'when' }], meta), 'when');
  assert.equal(cardFieldFormat('birth_date', ['name', { field: 'birth_date', format: 'text' }], meta), 'text');
});

test('G48: a field no column formats: a date as a date, a timestamp as a date and time, anything else as it is', () => {
  assert.equal(cardFieldFormat('birth_date', [], meta), 'date', 'G48: a date field');
  assert.equal(cardFieldFormat('created_at', ['created_at'], meta), 'datetime', 'G48: a timestamp field');
  assert.equal(cardFieldFormat('name', undefined, meta), undefined);
  assert.equal(cardFieldFormat('created_at', [], null), undefined, 'no metadata yet: no guess');
});

test('G-UX-5: a card badge takes the text format of the column showing its field, and stays a pill', () => {
  assert.equal(cardBadgeFormat('created_at', [{ field: 'created_at', format: 'date-numeric' }], meta), 'date-numeric', 'the column\'s format');
  assert.equal(cardBadgeFormat('birth_date', [], meta), 'date', 'a date field no column formats');
  assert.equal(cardBadgeFormat('name', [{ field: 'name', format: 'pill' }], meta), 'pill', 'a pill column: the pill');
  assert.equal(cardBadgeFormat('name', [{ field: 'name', format: 'badge' }], meta), 'pill', 'the older pill name');
  assert.equal(cardBadgeFormat('name', [{ field: 'name', format: 'nope' }], meta), 'pill', 'an unknown format: the pill');
  assert.equal(cardBadgeFormat('name', ['name'], meta), 'pill', 'no format: the pill');
});
