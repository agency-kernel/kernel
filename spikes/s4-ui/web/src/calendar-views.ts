// The records calendar's views as plain functions (no React): which view it opens on, the days a view shows, and the
// step of Previous / Next. Month, week, day and agenda (a week as a list); the block (calendar-block.tsx) draws them.

const DAY = 86_400_000;
/** The views the records calendar draws (the config's `views` gives which and in what order). */
export const VIEWS: readonly string[] = ['month', 'week', 'day', 'agenda'];
export const isoDay = (ms: number) => new Date(ms).toISOString().slice(0, 10);
export const dayMs = (d: string) => Date.parse(`${d}T00:00:00Z`);
/** Monday on or before a day. */
export const monday = (d: string) => dayMs(d) - ((new Date(dayMs(d)).getUTCDay() + 6) % 7) * DAY;
/** The view a calendar opens on: its `view` prop when it is one of the views offered, else the first one offered. */
export const initialView = (views: readonly string[], prop: unknown): string => (typeof prop === 'string' && views.includes(prop) ? prop : views[0]);
/** The days a view shows around its anchor day: a month's six weeks from the Monday on or before the 1st, a week
 * from its Monday (week and agenda), or the one day. */
export function viewDays(view: string, anchor: string): string[] {
  if (view === 'day') return [anchor];
  const weekly = view !== 'month';
  const first = weekly ? monday(anchor) : monday(`${anchor.slice(0, 7)}-01`);
  return Array.from({ length: weekly ? 7 : 42 }, (_, i) => isoDay(first + i * DAY));
}
/** The anchor one step before or after (`n` = -1 or 1): a day, a week, or a month (to its 1st). */
export function shiftAnchor(view: string, anchor: string, n: number): string {
  const a = new Date(dayMs(anchor));
  if (view === 'day') a.setUTCDate(a.getUTCDate() + n);
  else if (view !== 'month') a.setUTCDate(a.getUTCDate() + 7 * n);
  else a.setUTCMonth(a.getUTCMonth() + n, 1);
  return isoDay(a.getTime());
}
/** A source's per-item colour: `color_by` maps a field's value to a registry tone. */
export type ColorBy = { field: string; tone_map: Record<string, string> };
/** An item's tone: its `color_by` value's tone when the map names one, else its source's own tone (`fallback`), so a
 *  value the map leaves out (or a source without a map) keeps the legend colour. */
export function itemTone(colorBy: ColorBy | undefined, value: unknown, fallback: string, toneFor: (m: Record<string, string>, v: unknown) => string): string {
  const by = colorBy ? toneFor(colorBy.tone_map, value) : 'neutral';
  return by !== 'neutral' ? by : fallback;
}
/** A layer's reader choice (`choose`): the field, and whether a pick also keeps items with no value. */
export type Choose = { field: string; or_empty?: boolean };
/** Whether a layer's end field can be filtered on (G-PCC-PW16, rev8 #104): the kernel refuses a field its blueprint's
 *  `list.filter` does not name (list.not_filterable), which would empty the whole layer. Unknown contract: yes. */
export function endFilterable(meta: { list?: { filter?: readonly string[] } } | null | undefined, end: string): boolean {
  return !meta?.list?.filter || meta.list.filter.includes(end);
}
/** A layer's read window; `end` when the layer declares an end field (G-PCC-PW16), its bound typed as that field takes it. */
export type LayerWindow = { from: string; to: string; end?: { field: string; from: string } };
/** The read parameters of one layer: its start range as the `filter` (the list contract's typed filter), and the
 *  reader's pick. A pick is `f.<field>=<value>`; with `or_empty` it joins the filter as `value or empty` instead, so
 *  a zone's holidays come with those of no zone (G-PCB-7). No pick: every value. */
export function layerParams(start: string, range: LayerWindow, choose: Choose | undefined, pick: string | undefined): Record<string, string> {
  // G-PCC-PW16: a layer with an end reads what overlaps the window: begun before its end, and ended on or after its
  // start. An item with no end value, or a layer with no end field, is read by its start in the window, as before.
  // `end >= from OR start >= from` is that (an item's start is never after its end) with one level of nesting.
  const span = range.end ? overlap(start, range, range.end) : { field: start, op: 'range', from: range.from, to: range.to };
  if (!choose || !pick) return { filter: JSON.stringify(span) };
  if (!choose.or_empty) return { filter: JSON.stringify(span), [`f.${choose.field}`]: pick };
  const either = { or: [{ field: choose.field, op: 'eq', value: pick }, { field: choose.field, op: 'is_empty' }] };
  return { filter: JSON.stringify({ and: [...('and' in span ? span.and : [span]), either] }) };
}
function overlap(start: string, range: LayerWindow, end: { field: string; from: string }) {
  return { and: [{ field: start, op: 'range', to: range.to }, { or: [{ field: end.field, op: 'range', from: end.from }, { field: start, op: 'range', from: range.from }] }] };
}
