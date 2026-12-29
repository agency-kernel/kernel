// ds-paging-phone: reading a phone's list on, and which of its rows are near the screen (native/src/scroll/long-list.ts).
import test from 'node:test';
import assert from 'node:assert/strict';
import type { Row } from '@s4/runtime';
import { endsPage, NONE, readOn, rowsBetween, rowStarts, type Page } from '../../native/src/scroll/long-list.ts';

const row = (id: string): Row => ({ id, can: {} });
const rows = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i): Row => row(`r${from + i}`));
const server = (all: Row[]) => {
  const s = { all, asked: [] as [number, number][], read: async (offset: number, limit: number): Promise<Page> => (s.asked.push([offset, limit]), { rows: s.all.slice(offset, offset + limit), total: s.all.length, can: {} }) };
  return s;
};
const ids = (r: { rows: Row[] }) => r.rows.map((x) => x.id);

test('a list is read on from its last row, at most the largest page a read, to its end', async () => {
  const s = server(rows(1, 23));
  const one = await readOn(s.read, NONE, 10, 10);
  assert.deepEqual([one.rows.length, one.end, one.total], [10, false, 23]);
  const all = await readOn(s.read, one, 100, 10);
  assert.deepEqual(ids(all), ids({ rows: rows(1, 23) }));
  assert.equal(all.end, true);
  assert.ok(s.asked.every(([, limit]) => limit <= 10), 'NEVER ABOVE THE LARGEST PAGE');
});

test('rows removed, added or moved before the next page: read again from the start, none lost or twice', async () => {
  for (const change of [(a: Row[]) => a.slice(3), (a: Row[]) => [row('new'), ...a], (a: Row[]) => [...a].reverse()]) {
    const s = server(rows(1, 30));
    const one = await readOn(s.read, NONE, 10, 10);
    s.all = change(s.all);
    const all = await readOn(s.read, one, 100, 10);
    assert.deepEqual(ids(all), ids({ rows: s.all }), 'THE LIST AS IT IS NOW, EACH ROW ONCE');
  }
});

test('one row a read: a row removed meanwhile is seen by the total', async () => {
  const s = server(rows(1, 6));
  const one = await readOn(s.read, NONE, 3, 1);
  s.all = s.all.slice(1);
  assert.deepEqual(ids(await readOn(s.read, one, 100, 1)), ids({ rows: s.all }), 'THE TOTAL SAYS THE LIST CHANGED');
});

test('a list ends at its total, or where the server says there is no more, with no further read', async () => {
  const s = server(rows(1, 20));
  await readOn(s.read, NONE, 100, 10);
  assert.equal(s.asked.length, 3, 'NO READ PAST THE TOTAL');
  let n = 0;
  const all = await readOn(async () => (n++, { rows: rows(1, 5), can: {}, more: false }), NONE, 100, 10);
  assert.deepEqual([all.rows.length, all.end, n], [5, true, 1], 'NO READ PAST THE LAST');
});

test('a new start that fails keeps every row held; a refusal keeps none', async () => {
  const s = server(rows(1, 60));
  const held = await readOn(s.read, NONE, 30, 10);
  s.all = s.all.slice(1);
  let n = 0;
  const failing = (code: string, from: number) => async (o: number, l: number) => (++n > from ? { rows: [], can: {}, error: { code, params: {} } } : s.read(o, l));
  const bad = await readOn(failing('network.unreachable', 1), held, 40, 10);
  assert.deepEqual([bad.rows.length, bad.error?.code], [30, 'network.unreachable'], 'THE ROWS HELD STAY WHEN THE NEW START FAILS');
  const refused = await readOn(failing('access.query_denied', 0), held, 40, 10);
  assert.deepEqual([refused.rows.length, refused.error?.code], [0, 'access.query_denied'], 'A REFUSED LIST KEEPS NO ROW');
});

test('a list that changes at every read ends all the same, no row twice', async () => {
  const s = server(rows(1, 40));
  let n = 0;
  const all = await readOn((o, l) => ((s.all = [row(`n${n++}`), ...s.all]), s.read(o, l)), NONE, 1000, 10);
  assert.equal(new Set(ids(all)).size, all.rows.length);
});

test('a list another filter replaced is not read on: its next page is never asked for', async () => {
  const s = server(rows(1, 40));
  let asked = 0;
  let shown = true;
  await readOn((o, l) => ((asked += 1), (shown = asked < 2), s.read(o, l)), NONE, 40, 10, () => shown);
  assert.equal(asked, 2, 'A LIST LEFT BEHIND IS NOT READ ON');
});

test('a read that fails keeps the rows and says why; an empty page ends a list with no total', async () => {
  const s = server(rows(1, 30));
  const one = await readOn(s.read, NONE, 10, 10);
  const bad = await readOn(async () => ({ rows: [], can: {}, error: { code: 'network.unreachable', params: {} } }), one, 20, 10);
  assert.deepEqual([bad.rows.length, bad.end, bad.error?.code], [10, false, 'network.unreachable']);
  const end = await readOn(async (o) => ({ rows: o < 10 ? rows(1, 10).slice(o) : [], can: {} }), NONE, 50, 10);
  assert.deepEqual([end.rows.length, end.end], [10, true]);
});

test('the rows near the screen: measured heights, the mean for the others, never none of a list', () => {
  const starts = rowStarts(['a', 'b', 'c', 'd'], new Map([['a', 90], ['b', 110]]), 10);
  assert.deepEqual(starts, [0, 100, 220, 330, 440]);
  assert.deepEqual(rowsBetween(starts, -500, 50), [0, 1]);
  assert.deepEqual(rowsBetween(starts, 150, 300), [1, 3]);
  assert.deepEqual(rowsBetween(starts, 9000, 9900), [3, 4], 'PAST THE END: ITS LAST ROW');
  assert.deepEqual(rowsBetween([0], 0, 100), [0, 0]);
});

test('what stands under a list: by the way its page is laid out', () => {
  const b = (id: string) => ({ type: 'block', id });
  const list = b('list');
  const of = (type: string, children: object[], more: object = {}) => ({ type, id: type, children, ...more });
  const drawer = (...children: object[]) => of('region', children, { drawer: { open_on: 'id' } });
  const split = (primary: object[], secondary: object[], collapse?: string) => ({ type: 'split', id: 's', primary, secondary, collapse });
  const tabs = (...all: object[][]) => ({ type: 'tabs', id: 't', tabs: all.map((children) => ({ children })) });
  const last = (n: object) => endsPage(n, 'list');
  assert.equal(last(of('stack', [b('tile'), list])), true);
  assert.equal(last(of('stack', [list, b('tile')])), false, 'A TILE UNDER IT');
  assert.equal(last(of('stack', [of('region', [list]), b('tile')])), false, 'UNDER THE PART IT IS IN');
  assert.equal(last(of('stack', [list, drawer(b('detail'))])), true, 'A DRAWER IS NOT UNDER IT');
  assert.equal(last(of('stack', [drawer(b('detail'), list), b('tile')])), true, 'IN A DRAWER: THE DRAWER IS THE PAGE');
  assert.equal(last(of('stack', [drawer(list, b('note'))])), false);
  assert.equal(last(tabs([list], [b('other')])), true, 'ANOTHER TAB IS NOT UNDER IT');
  assert.equal(last(of('stack', [tabs([list], [b('other')]), b('tile')])), false);
  assert.equal(last(split([list], [b('side')])), true, 'BESIDE IT IS NOT UNDER IT');
  assert.equal(last(split([list], [b('side')], 'stack')), false, 'TWO PANES STACKED');
  assert.equal(last({ type: 'repeat', id: 'r', template: list }), false);
  assert.equal(last(of('stack', [b('tile')])), false);
});
