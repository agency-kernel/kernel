// Platform-neutral rules of the native records calendar, the web calendar's (web/src/calendar-block.tsx): the days a
// view shows, the read window, and the entries items make on the wall days they cover in their own zone.
import { getPath, spanDays, toneFor, toneOf, wallOf, type Row, type ToneName } from '@s4/runtime';

export const DAY = 86_400_000;
export const MAIN = 'main';
export const VIEWS = ['month', 'week', 'agenda'];
export type Layer = {
  id: string;
  label?: string;
  query: string;
  args?: Record<string, string>;
  event: { title: string; start: string; end?: string };
  zone_field?: string;
  item_route?: { route: string; args?: Record<string, string> };
  default_on?: boolean;
  tone?: string;
  color_by?: { field: string; tone_map: Record<string, string> };
  choose?: { field: string; label?: string; options: string[]; value?: string; or_empty?: boolean };
};
export type Placed = { r: Row; l: Layer; tone: ToneName; key: string; day: string; time: string; continued: boolean; allDay: boolean };

const isDateOnly = (v: unknown) => typeof v === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(v);
export const isoDay = (ms: number) => new Date(ms).toISOString().slice(0, 10);
export const dayMs = (d: string) => Date.parse(`${d}T00:00:00Z`);
/** A `YYYY-MM-DD` day that exists, else null. */
export const validDay = (d: unknown) => (typeof d === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(d) && !Number.isNaN(Date.parse(`${d}T00:00:00Z`)) ? d : null);
/** Monday on or before a day. */
export const monday = (d: string) => dayMs(d) - ((new Date(dayMs(d)).getUTCDay() + 6) % 7) * DAY;

/** The views a block offers (known ones, agenda when none), and the one shown: the chosen one while still offered. */
export function viewsOf(views: unknown, chosen: string): { views: string[]; view: string } {
  const offered = (Array.isArray(views) ? views : ['agenda']).filter((v) => VIEWS.includes(v));
  const vs = offered.length ? offered : ['agenda'];
  return { views: vs, view: vs.includes(chosen) ? chosen : vs[0] };
}

/** The days a view shows around its anchor: the anchor's week (Monday first), or the six weeks around its month. */
export function daysOf(view: string, anchor: string): string[] {
  const weekly = view !== 'month';
  const first = weekly ? monday(anchor) : monday(`${anchor.slice(0, 7)}-01`);
  return Array.from({ length: weekly ? 7 : 42 }, (_, i) => isoDay(first + i * DAY));
}

/** The anchor moved by n weeks (week, agenda) or n months (month, to its first day). */
export function shifted(view: string, anchor: string, n: number): string {
  const a = new Date(dayMs(anchor));
  if (view !== 'month') a.setUTCDate(a.getUTCDate() + 7 * n);
  else a.setUTCMonth(a.getUTCMonth() + n, 1);
  return isoDay(a.getTime());
}

/** One entry per wall day an item covers in its own zone, for every shown layer; dates-only items are all-day. */
export function place(layers: Layer[], rowsOf: (i: number) => Row[], hidden: ReadonlySet<string>, days: string[]): Placed[] {
  return layers.flatMap((l, li) => {
    if (hidden.has(l.id)) return [];
    const zone = (r: Row) => (l.zone_field && r[l.zone_field] ? String(r[l.zone_field]) : undefined);
    return rowsOf(li).flatMap((r) => {
      const startV = getPath(r, l.event.start);
      const endV = l.event.end ? getPath(r, l.event.end) : null;
      const allDay = isDateOnly(startV);
      const w = allDay ? { day: String(startV), time: '' } : wallOf(startV, zone(r));
      if (!w) return [];
      const end = allDay ? (isDateOnly(endV) ? { day: String(endV), time: '23:59' } : null) : endV ? wallOf(endV, zone(r)) : null;
      const by = l.color_by ? toneFor(l.color_by.tone_map, getPath(r, l.color_by.field)) : 'neutral';
      const tone = by !== 'neutral' ? by : toneOf(l.tone);
      return spanDays(w, end, days[0], days[days.length - 1]).map((day) => ({ r, l, tone, key: `${l.id}:${String(r.id)}`, day, time: day === w.day ? w.time : '00:00', continued: !allDay && day !== w.day, allDay }));
    });
  });
}

/** A day's entries: all-day first, then those continued from the day before, then by start time. */
export function onDay(placed: Placed[], d: string): Placed[] {
  return placed.filter((x) => x.day === d).sort((a, b) => Number(b.allDay) - Number(a.allDay) || Number(b.continued) - Number(a.continued) || a.time.localeCompare(b.time));
}

/** An entry's text: its title, with its start time, or marked as continued. */
export function entryText(x: Placed, continued: string): string {
  const title = String(getPath(x.r, x.l.event.title) ?? '');
  return x.allDay ? title : x.continued ? `${title} (${continued})` : `${x.time} ${title}`;
}
