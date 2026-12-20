// weekly-grid@1 (block B4): rows become windows by day, a selection covers whole cells, a new window is created with
// typed minutes and the bound fixed values; the compiler sends the grid only with its query and each write only
// with its command.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, type ScreenDoc } from '@s4/schema';
import { covering, createBody, hhmm, minutesOf, overlaps, rangeOf, slots, today, windowsByDay } from '../../web/src/blocks/weekly-grid/logic.ts';
import { addWeeklyPage, GRID, WEEKLY, WEEKLY_PAGE_ID, WEEKLY_QUERY } from '../weekly-grid.ts';
import { bundleFor, core } from './helpers.ts';

const F = { day: 'weekday', start: 'start_minute', end: 'end_minute' };

test('rows become whole windows by day, sorted; anything else is left out', () => {
  const rows = [
    { id: 'b', weekday: 'mon', start_minute: 600, end_minute: 660 },
    { id: 'a', weekday: 'mon', start_minute: 540, end_minute: 570 },
    { id: 'c', weekday: 'sat', start_minute: 540, end_minute: 600 }, // a day not shown
    { id: 'd', weekday: null, start_minute: 0, end_minute: 1440 }, // a date-range exception: no day
    { id: 'e', weekday: 'tue', start_minute: 600, end_minute: 600 }, // empty
    { id: 'f', weekday: 'tue', start_minute: 'x', end_minute: 600 },
    { weekday: 'tue', start_minute: 60, end_minute: 120 }, // no id
    { id: 'g', weekday: 'tue', start_minute: 1400, end_minute: 1500 }, // past midnight
  ];
  const w = windowsByDay(rows, F, ['mon', 'tue']);
  assert.deepEqual(
    w.mon.map((x) => x.id),
    ['a', 'b'],
  );
  assert.deepEqual(w.tue, []);
});

test('cells, coverage, selections and overlaps', () => {
  assert.deepEqual(slots(8, 10, 30), [480, 510, 540, 570]);
  assert.equal(slots(0, 24, 60).length, 24);
  assert.equal(hhmm(540), '09:00');
  assert.equal(hhmm(1440), '24:00');
  assert.equal(minutesOf('9:30'), 570);
  assert.equal(minutesOf('24:00'), 1440);
  assert.equal(minutesOf('25:00'), null);
  assert.equal(minutesOf('09:75'), null);
  const ws = [{ id: 'a', day: 'mon', start: 545, end: 600 }];
  assert.equal(covering(ws, 540, 30)?.id, 'a', 'a window starting inside a cell covers it');
  assert.equal(covering(ws, 600, 30), undefined, 'the end is exclusive');
  assert.deepEqual(rangeOf(600, 540, 30), { start: 540, end: 630 }, 'either order, whole cells');
  assert.equal(overlaps(ws, 600, 660), false);
  assert.equal(overlaps(ws, 590, 660), true);
});

test('a new window is the bound fixed values then the typed window; empty bindings are left out', () => {
  assert.deepEqual(createBody(F, { party_id: 'p1', site_id: '', kind: 'available', weekday: 'sun' }, 'mon', 540, 600), { party_id: 'p1', kind: 'available', weekday: 'mon', start_minute: 540, end_minute: 600 });
  assert.match(today(new Date(2026, 0, 5)), /^2026-01-05$/);
});

test('schema: fields required, hours ordered, steps of 15, 30 or 60', () => {
  const s = BLOCK_PROPS['weekly-grid@1'];
  assert.ok(s.safeParse(GRID.props).success);
  assert.ok(!s.safeParse({ ...GRID.props, fields: undefined }).success);
  assert.ok(!s.safeParse({ ...GRID.props, hours: { from: 12, to: 8 } }).success);
  assert.ok(!s.safeParse({ ...GRID.props, step: 20 }).success);
  assert.ok(!s.safeParse({ ...GRID.props, days: [] }).success);
});

const doc = (b: any, roles: string[]) => compileScreen(b, { roles, size: 'large', client: core.clients[0], locale: 'en', route: WEEKLY_PAGE_ID }).doc as ScreenDoc;
const grid = (d: ScreenDoc) => {
  let out: any;
  walkDoc(d.root, (n) => n.type === 'block' && n.id === 'week' && (out = n));
  return out;
};

test('the grid is sent with its query; each write only with its command', () => {
  const t = 'oakridge-tutoring';
  const all = bundleFor(t, (f) => addWeeklyPage(f));
  assert.deepEqual(all.errors, []);
  const g = grid(doc(all.bundle, ['manager']));
  assert.equal(g.props.create.command, WEEKLY.create);
  assert.equal(g.props.remove.command, WEEKLY.remove);
  // read-only: neither command
  const ro = grid(doc(bundleFor(t, (f) => addWeeklyPage(f, ['manager'], [])).bundle, ['manager']));
  assert.ok(ro && !ro.props.create && !ro.props.remove);
  // add only
  const addOnly = grid(doc(bundleFor(t, (f) => addWeeklyPage(f, ['manager'], [WEEKLY.create])).bundle, ['manager']));
  assert.ok(addOnly.props.create && !addOnly.props.remove);
  // no query: no grid (and the page then shows nothing it may read)
  const noQuery = bundleFor(t, (f) => (addWeeklyPage(f), (f.cedar.roles.manager.queries = f.cedar.roles.manager.queries.filter((q: string) => q !== WEEKLY_QUERY)))).bundle;
  assert.equal(grid(doc(noQuery, ['manager'])), undefined);
});

test('G-PCA-15 the grid takes its own unbound note, a pack string, localised by the compiler', () => {
  assert.ok(BLOCK_PROPS['weekly-grid@1'].safeParse({ ...GRID.props, unbound: 'This tutor has no account yet.' }).success, 'PCA-15: UNBOUND ACCEPTED');
  assert.ok(!BLOCK_PROPS['weekly-grid@1'].safeParse({ ...GRID.props, unbound: 3 }).success, 'a note is text');
  const b = bundleFor('oakridge-tutoring', (f: any) => {
    addWeeklyPage(f);
    f.pages[WEEKLY_PAGE_ID].layout.children[0].props.unbound = { t: 'weekly.overlap' }; // any declared string stands for the pack's own
  });
  assert.deepEqual(b.errors, []);
  const g = grid(doc(b.bundle, ['manager']));
  assert.equal(g.props.unbound, 'This overlaps a time already set.', 'PCA-15: THE NOTE IS SENT LOCALISED');
});
