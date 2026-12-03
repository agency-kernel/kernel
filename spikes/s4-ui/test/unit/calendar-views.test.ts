// Calendar views (lane KV): the records calendar draws month, week, day and agenda; `view` picks the one it opens on
// (default: the first offered, as before); each view shows its days around the anchor and Previous / Next step by
// its own unit.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { initialView, shiftAnchor, viewDays, VIEWS } from '../../web/src/calendar-views.ts';
import { BLOCK_PROPS } from '@s4/schema';

test('the records calendar draws month, week, day and agenda', () => {
  assert.deepEqual([...VIEWS].sort(), ['agenda', 'day', 'month', 'week']);
});

test('view: the calendar opens on it when offered; absent or not offered, on the first view (as before)', () => {
  assert.equal(initialView(['month', 'week', 'day'], 'week'), 'week', 'view picks the view the calendar opens on');
  assert.equal(initialView(['month', 'week', 'day'], undefined), 'month', 'no view prop: the first offered view');
  assert.equal(initialView(['month', 'week'], 'day'), 'month', 'a view not offered here (this size class) gives way to the first');
  for (const bad of ['', 'year', 3, null, '__proto__']) assert.equal(initialView(['agenda', 'day'], bad), 'agenda', String(bad));
});

test('the days of each view around the anchor', () => {
  assert.deepEqual(viewDays('day', '2027-03-17'), ['2027-03-17'], 'the day view shows its one day');
  const week = viewDays('week', '2027-03-17');
  assert.deepEqual([week[0], week[6], week.length], ['2027-03-15', '2027-03-21', 7], 'Monday to Sunday');
  assert.deepEqual(viewDays('agenda', '2027-03-17'), week, 'the agenda lists the week');
  const month = viewDays('month', '2027-03-17');
  assert.deepEqual([month[0], month.length], ['2027-03-01', 42], 'six weeks from the Monday on or before the 1st');
  // across the March daylight-saving change, days stay whole calendar days
  assert.deepEqual(viewDays('week', '2027-03-28'), ['2027-03-22', '2027-03-23', '2027-03-24', '2027-03-25', '2027-03-26', '2027-03-27', '2027-03-28']);
});

test('Previous and Next step by the view: a day, a week, a month (to its 1st)', () => {
  assert.equal(shiftAnchor('day', '2027-03-31', 1), '2027-04-01', 'day: the next day, across a month end');
  assert.equal(shiftAnchor('day', '2027-01-01', -1), '2026-12-31');
  assert.equal(shiftAnchor('week', '2027-03-17', 1), '2027-03-24');
  assert.equal(shiftAnchor('agenda', '2027-03-17', -1), '2027-03-10');
  assert.equal(shiftAnchor('month', '2027-01-31', 1), '2027-02-01');
});

test('the schema already takes the day view; `view` is a line for lane UIFIX', () => {
  const props = { query: 'q.x', views: ['month', 'week', 'day', 'agenda'], event: { title: 't', start: 's', end: 'e' } };
  assert.ok(BLOCK_PROPS['calendar@1'].safeParse(props).success);
});
