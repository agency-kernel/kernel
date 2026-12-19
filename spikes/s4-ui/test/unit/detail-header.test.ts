// G-PCA-13: a records detail's subtitle line (runtime detailSubtitle): fields joined with " · ", empty ones left out,
// each in the format a list draws it (a date as a date, never ISO text).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { detailSubtitle } from '@s4/runtime';

const meta = { fields: [{ name: 'born', type: 'date', options: [] }, { name: 'first_name', type: 'text', options: [] }] } as any;
const row = { id: 'x', first_name: 'Ada', email: '', phone: null, born: '1990-04-02', can: {} } as any;

test('G-PCA-13: the subtitle joins the fields that have a value, each in its format', () => {
  const seen: [string, unknown, string | undefined][] = [];
  const line = detailSubtitle(['first_name', 'email', 'phone', 'born'], row, meta, (f, v, fmt) => (seen.push([f, v, fmt]), `${f}=${v}`));
  assert.equal(line, 'first_name=Ada · born=1990-04-02', 'G-PCA-13 EMPTY FIELDS LEFT OUT');
  assert.deepEqual(seen.map((s) => s[2]), [undefined, 'date'], 'G-PCA-13 A DATE IN ITS FORMAT');
  assert.equal(detailSubtitle(['email', 'phone'], row, meta, (f) => f), null, 'no value at all: no line');
  assert.equal(detailSubtitle(undefined, row, meta, (f) => f), null);
});
