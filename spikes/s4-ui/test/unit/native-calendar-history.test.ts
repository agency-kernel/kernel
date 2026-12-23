// Native records calendar and history (lane KN-2): the calendar of a fixture tenant's page (its props as compiled for
// a size class) places each session on the wall day of its own zone, in agenda, week and month, with layers and its
// states; the history block labels each trail entry from the metadata. Rendered through react-native-web.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createElement as h } from 'react';
import { parse } from 'yaml';
import { BLOCK_PROPS } from '@s4/schema';
import { html, recordsCtx, textOf } from './native-render.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const { CalendarView } = await import('../../native/src/blocks/records/calendar.tsx');
const { HistoryView } = await import('../../native/src/blocks/records/history.tsx');
const cal = await import('../../native/src/blocks/records/calendar-logic.ts');

const page = parse(readFileSync(join(SPIKE, 'fixtures/tenants/oakridge-tutoring/pages/calendar.yaml'), 'utf8'));
const authored = page.layout.children.find((n: any) => n.block === 'calendar@1');
/** The block as compiled for one size class: `views` given per class becomes that class's list. */
const compiled = (views: string[], extra: Record<string, unknown> = {}) => ({ ...authored, actions: [], props: { ...authored.props, views, ...extra } });
const data = (rows: any[], over: Record<string, unknown> = {}) => ({ res: { rows, can: {}, total: rows.length }, loading: false, error: null, ...over }) as any;
// Monday 2 Nov 2026 week; a late session in New York is on Tuesday there (Wednesday in UTC).
const ROWS = [
  { id: 's1', title: 'Maths', starts_at: '2026-11-03T09:00:00Z', ends_at: '2026-11-03T10:00:00Z', time_zone: 'Europe/Paris', can: {} },
  { id: 's2', title: 'Late reading', starts_at: '2026-11-04T02:00:00Z', ends_at: '2026-11-04T03:00:00Z', time_zone: 'America/New_York', can: {} },
];
const view = (node: any, v: string, reads = [data(ROWS)], over: Record<string, unknown> = {}) =>
  html(h(CalendarView, { node, ctx: recordsCtx(), reads, view: v, setView() {}, anchor: '2026-11-04', setAnchor() {}, today: () => '2026-11-04', hidden: new Set<string>(), toggle() {}, picks: {}, pick() {}, ...over } as any));

test('calendar@1 fixture case: valid props; agenda lists only days with items, at their wall time in their zone', () => {
  assert.ok(BLOCK_PROPS['calendar@1'].safeParse(authored.props).success);
  const out = view(compiled(['agenda']), 'agenda');
  assert.match(out, /data-testid="day-2026-11-03"/);
  assert.doesNotMatch(out, /data-testid="day-2026-11-05"/, 'a day without items is not listed');
  const t = textOf(out);
  assert.ok(t.includes('10:00 Maths'), 'Paris wall time');
  assert.ok(t.includes('21:00 Late reading'), 'New York wall time, on its own day');
  assert.match(out, /href="#\/page\.sessions\?id=s1"/, 'an item leads to its route');
  assert.equal((out.match(/role="button"/g) ?? []).length, 3, 'one view offered: no view switch, only previous, today, next');
});

test('calendar views: week shows the seven days, month a six-week grid; a view no longer offered gives way', () => {
  const node = compiled(['month', 'week', 'agenda']);
  const week = view(node, 'week');
  assert.equal((week.match(/data-testid="day-/g) ?? []).length, 7);
  const month = view(node, 'month');
  assert.equal((month.match(/<li aria-label="[^"]+" role="listitem"|aria-label="[^"]+" role="listitem"/g) ?? []).length, 42, 'six weeks of days');
  assert.match(month, /aria-pressed="true"[^>]*>(?:(?!<\/button>).)*calendar\.month/, 'the month view is the pressed one');
  assert.deepEqual(cal.viewsOf(['agenda'], 'month'), { views: ['agenda'], view: 'agenda' });
  assert.deepEqual(cal.viewsOf(['nope'], ''), { views: ['agenda'], view: 'agenda' });
});

test('calendar states and layers: loading, empty range, the read refused, a hidden layer draws nothing', () => {
  const node = compiled(['agenda']);
  assert.match(view(node, 'agenda', [data([], { loading: true })]), /aria-busy="true"/);
  assert.match(textOf(view(node, 'agenda', [data([])])), /No items in this range/);
  const refused = view(node, 'agenda', [data([], { error: { code: 'access.query_denied', params: { query: 'q.sessions.calendar' } } })]);
  assert.match(refused, /role="alert"/);
  const layered = compiled(['agenda'], { layers: [{ id: 'hol', label: 'Holidays', query: 'q.holidays', event: { title: 'name', start: 'day' }, tone: 'warning' }] });
  const both = textOf(view(layered, 'agenda', [data(ROWS), data([{ id: 'h1', name: 'Armistice', day: '2026-11-05', can: {} }])]));
  assert.ok(both.includes('Armistice') && both.includes('Holidays'), 'an all-day layer item and its toggle');
  const hidden = textOf(view(layered, 'agenda', [data(ROWS), data([{ id: 'h1', name: 'Armistice', day: '2026-11-05', can: {} }])], { hidden: new Set(['hol']) }));
  assert.ok(!hidden.includes('Armistice'), 'a hidden layer draws nothing');
  // a refused extra layer says so beside its toggle; the main layer still draws, and a hidden one says nothing
  const refusal = data([], { error: { code: 'access.query_denied', params: { query: 'q.holidays' } } });
  const layerRefused = view(layered, 'agenda', [data(ROWS), refusal]);
  assert.match(layerRefused, /data-testid="layer-refused-hol"/);
  assert.ok(textOf(layerRefused).includes('You cannot see this list (q.holidays).') && textOf(layerRefused).includes('Maths'));
  assert.doesNotMatch(view(layered, 'agenda', [data(ROWS), refusal], { hidden: new Set(['hol']) }), /layer-refused/);
});

test('calendar logic: days of a view, shifting, an item past midnight on both days', () => {
  assert.deepEqual(cal.daysOf('week', '2026-11-04').slice(0, 2), ['2026-11-02', '2026-11-03']);
  assert.equal(cal.daysOf('month', '2026-11-15')[0], '2026-10-26', 'the Monday on or before the 1st');
  assert.equal(cal.shifted('week', '2026-11-04', 1), '2026-11-11');
  assert.equal(cal.shifted('month', '2026-01-31', 1), '2026-02-01');
  const l = { id: 'main', query: 'q', event: { title: 'title', start: 's', end: 'e' } };
  const placed = cal.place([l], () => [{ id: 'x', title: 'Night', s: '2026-11-03T22:00:00Z', e: '2026-11-04T01:00:00Z', can: {} }], new Set(), cal.daysOf('week', '2026-11-04'));
  assert.deepEqual(placed.map((p: any) => [p.day, p.continued]), [['2026-11-03', false], ['2026-11-04', true]]);
  assert.equal(cal.entryText(placed[1], 'continued'), 'Night (continued)');
});

// ---- history@1
const META = {
  entity: 'session',
  label: 'Session',
  fields: [],
  states: [{ value: 'planned', label: 'Planned' }, { value: 'cancelled', label: 'Cancelled' }],
  status_field: 'status',
  commands: { cancel_it: { label: 'Called off', from: ['planned'], fields: [], inputs: [{ name: 'reason', label: 'Why', type: 'enum', options: [{ value: 'ill', label: 'Illness' }] }] } },
} as any;
const TRAIL = [
  { id: 'e2', at: '2026-11-03T10:00:00Z', action: 'cancel_it', by_me: false, cause: 'user', from_state: 'planned', to_state: 'cancelled', inputs: { reason: 'ill' }, can: {} },
  { id: 'e1', at: '2026-11-01T10:00:00Z', action: 'create', by_me: true, cause: 'user', inputs: null, can: {} },
];
const hctx = () => recordsCtx({ s: (k: string, f?: string) => ({ 'history.action.create': 'Created' } as Record<string, string>)[k] ?? f ?? k });
const trail = { type: 'block', id: 'trail', block: 'history@1', props: { query: 'q.session.history', args: { id: 'params.id' } }, actions: [] };

test('history@1 fixture case: each entry labelled from the metadata, newest first, state change and inputs', () => {
  assert.ok(BLOCK_PROPS['history@1'].safeParse(trail.props).success);
  const t = textOf(html(h(HistoryView, { node: trail, ctx: hctx(), meta: META, data: data(TRAIL) })));
  assert.ok(t.indexOf('Called off') < t.indexOf('Created'), 'newest first, command label from the metadata');
  assert.ok(t.includes('Planned → Cancelled'), 'state change with state labels');
  assert.ok(t.includes('Why: Illness'), 'an input by its option label');
  assert.ok(t.includes('You'), 'my own entry');
});

test('history states and filter: empty, refused, truncated, only the actions asked for', () => {
  assert.match(textOf(html(h(HistoryView, { node: trail, ctx: hctx(), meta: META, data: data([]) }))), /No changes yet/);
  assert.match(html(h(HistoryView, { node: trail, ctx: hctx(), meta: META, data: data([], { error: { code: 'access.query_denied', params: { query: 'q' } } }) })), /role="alert"/);
  assert.match(textOf(html(h(HistoryView, { node: trail, ctx: hctx(), meta: META, data: data(TRAIL, { res: { rows: TRAIL, can: {}, total: 3 } }) }))), /Older changes are not shown/);
  const only = textOf(html(h(HistoryView, { node: { ...trail, props: { ...trail.props, actions: ['create'] } }, ctx: hctx(), meta: META, data: data(TRAIL) })));
  assert.ok(!only.includes('Called off') && only.includes('Created'));
});

test('no DOM in the native calendar and history', () => {
  for (const f of ['records/calendar.tsx', 'records/calendar-logic.ts', 'records/history.tsx']) {
    const src = readFileSync(join(SPIKE, 'native/src/blocks', f), 'utf8').replace(/\/\/.*$|\/\*[\s\S]*?\*\//gm, '');
    assert.doesNotMatch(src, /\b(document|window)\b/, f);
  }
});

test('history@1 gives a reader outside the agency zone their own time too (k-timezone-badge, rev8 #102)', () => {
  // reader zone: the machine's; pick an agency zone sure to differ from it at that instant
  const reader = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const agency = reader === 'Pacific/Auckland' ? 'Europe/Paris' : 'Pacific/Auckland';
  const ctx = recordsCtx({ doc: { strings: { 'runtime.your_time': '{time} your time' }, settings: { time_zone: agency }, root: { type: 'stack', id: 'root', children: [] } } });
  const t = textOf(html(h(HistoryView, { node: trail, ctx, meta: META, data: data(TRAIL) })));
  assert.match(t, /your time/, `the trail's times carry the reader's own: ${t}`);
});
