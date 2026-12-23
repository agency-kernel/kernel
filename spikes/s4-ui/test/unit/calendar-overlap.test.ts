// G-PCC-PW16: a calendar layer that declares an end is read by overlap with the window (begun before its end, and
// ended on or after its start), so an item begun before the visible days shows. A layer with no end keeps its read by
// start. The filter stays within the kernel's default nesting (records.filter_max_depth 3): one `or` inside the `and`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { layerParams } from '../../web/src/calendar-views.ts';

const plainRange = { from: '2027-03-13', to: '2027-03-23' };
const range = { ...plainRange, end: { field: 'ends_on', from: '2027-03-13' } };
const overlap = [
  { field: 'starts_on', op: 'range', to: '2027-03-23' },
  { or: [{ field: 'ends_on', op: 'range', from: '2027-03-13' }, { field: 'starts_on', op: 'range', from: '2027-03-13' }] },
];
const depth = (g: any): number => (g.and ?? g.or ? 1 + Math.max(...(g.and ?? g.or).map(depth)) : 0);

test('G-PCC-PW16: a layer with an end reads what overlaps the window; one with no end reads by its start', () => {
  assert.deepEqual(JSON.parse(layerParams('starts_on', range, undefined, undefined).filter), { and: overlap }, 'CALENDAR: A LAYER WITH AN END IS READ BY OVERLAP');
  assert.deepEqual(JSON.parse(layerParams('valid_from', plainRange, undefined, undefined).filter), { field: 'valid_from', op: 'range', ...plainRange }, 'no end: by its start, as before');
});

test('G-PCC-PW16: a zone pick goes beside the overlap, as f.<field> or, with or_empty, as one more group', () => {
  const plain = layerParams('starts_on', range, { field: 'zone' }, 'B');
  assert.equal(plain['f.zone'], 'B');
  assert.deepEqual(JSON.parse(plain.filter), { and: overlap });
  const kept = JSON.parse(layerParams('starts_on', range, { field: 'zone', or_empty: true }, 'B').filter);
  assert.deepEqual(kept, { and: [...overlap, { or: [{ field: 'zone', op: 'eq', value: 'B' }, { field: 'zone', op: 'is_empty' }] }] });
  assert.ok(depth(kept) <= 2, `within the kernel's default filter depth: ${depth(kept)}`);
});

// The read, applied as the kernel applies a range (from included, to excluded), keeps the three cases of the row.
test('G-PCC-PW16: begun before and ending inside, spanning the window, and ended before it', () => {
  const f = JSON.parse(layerParams('starts_on', range, undefined, undefined).filter);
  const holds = (r: any, g: any): boolean =>
    g.and ? g.and.every((x: any) => holds(r, x)) : g.or ? g.or.some((x: any) => holds(r, x)) : r[g.field] != null && (g.from === undefined || r[g.field] >= g.from) && (g.to === undefined || r[g.field] < g.to);
  assert.ok(holds({ starts_on: '2027-03-01', ends_on: '2027-03-16' }, f), 'begun before, ends inside');
  assert.ok(holds({ starts_on: '2027-02-01', ends_on: '2027-04-30' }, f), 'spans the window');
  assert.ok(!holds({ starts_on: '2027-03-01', ends_on: '2027-03-08' }, f), 'ended before');
  assert.ok(holds({ starts_on: '2027-03-15', ends_on: null }, f), 'no end value, starts inside');
  assert.ok(!holds({ starts_on: '2027-03-01', ends_on: null }, f), 'no end value, started before');
  assert.ok(!holds({ starts_on: '2027-03-25', ends_on: '2027-03-26' }, f), 'starts after');
});
