// Calendar placement shared by renderers: the wall date and time of an instant in an item's own zone, and the wall
// days an item covers, so one that runs past midnight shows on every day it spans (not only on its start day).

const DAY = 86_400_000;
const dayMs = (d: string) => Date.parse(`${d}T00:00:00Z`);
const isoDay = (ms: number) => new Date(ms).toISOString().slice(0, 10);

export type Wall = { day: string; time: string };

/** Wall date and time (`YYYY-MM-DD`, `HH:mm`) of an instant in a zone, else in the reader's zone; null for a value
 *  that is no instant. A zone the runtime does not know falls back to the reader's. */
export function wallOf(v: unknown, zone?: string): Wall | null {
  if (v === null || v === undefined || v === '') return null;
  const d = new Date(String(v));
  if (Number.isNaN(d.getTime())) return null;
  const fmt = (timeZone?: string) =>
    new Intl.DateTimeFormat('en-US', { timeZone, hourCycle: 'h23', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' });
  let f: Intl.DateTimeFormat;
  try {
    f = fmt(zone);
  } catch {
    f = fmt(undefined);
  }
  const p = Object.fromEntries(f.formatToParts(d).map((x) => [x.type, x.value]));
  return { day: `${p.year}-${p.month}-${p.day}`, time: `${p.hour}:${p.minute}` };
}

/** Days read before the window: a day for a wall date in a zone ahead of UTC, and one more for an item that starts the
 *  evening before and runs into the window. The list contract filters on the start only, so an item that starts
 *  earlier than this (one longer than about a day) is not read. */
export const READ_DAYS_BEFORE = 2;
/** Days read after the window's last day: a wall date in a zone behind UTC. */
export const READ_DAYS_AFTER = 2;

/** The bounds to read the items of the window `[first, last]` (both `YYYY-MM-DD`) by their start. A start field of
 *  type `date` (the entity metadata's; a holiday's `starts_on`) takes calendar dates, `YYYY-MM-DD`: the kernel's range
 *  filter refuses an instant there (G69). Any other start takes instants. */
export function readWindow(first: string, last: string, startType?: string): { from: string; to: string } {
  const from = dayMs(first) - READ_DAYS_BEFORE * DAY;
  const to = dayMs(last) + READ_DAYS_AFTER * DAY;
  return startType === 'date' ? { from: isoDay(from), to: isoDay(to) } : { from: new Date(from).toISOString(), to: new Date(to).toISOString() };
}

/** The type of a layer's start field in its entity's metadata, or undefined while the metadata is not known. */
export function startTypeOf(meta: { fields?: readonly { name: string; type: string }[] } | null | undefined, start: string): string | undefined {
  // a refused metadata read can resolve to a body with no `fields`: the type is then unknown (an instant window)
  return meta?.fields?.find((f) => f.name === start)?.type;
}

/**
 * The wall days, among `[first, last]` (both `YYYY-MM-DD`), that an item from `start` to `end` covers: its start's day
 * through its end's day. An end at midnight closes the day before (a session until 00:00 does not show the next day);
 * no end, or an end not after the start, covers the start's day only. At most the window's days are listed.
 */
export function spanDays(start: Wall, end: Wall | null, first: string, last: string): string[] {
  let to = start.day;
  if (end && (end.day > start.day || (end.day === start.day && end.time > start.time))) {
    to = end.day > start.day && end.time === '00:00' ? isoDay(dayMs(end.day) - DAY) : end.day;
  }
  const from = start.day > first ? start.day : first;
  if (to > last) to = last;
  const out: string[] = [];
  for (let t = dayMs(from); t <= dayMs(to); t += DAY) out.push(isoDay(t));
  return out;
}
