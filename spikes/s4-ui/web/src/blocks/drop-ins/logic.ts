// What the drop-ins block shows, platform-neutral and pure: the block renders it.
import { bothTimes, type DropIns, type DropIn } from '@s4/runtime';

/** At most this many sessions under way are listed: the kernel caps its own list (`queue.listed_max`, max 200). */
export const SHOWN_MAX = 50;

export type Shown = { now: DropIn[]; next: DropIn | null; empty: boolean };

/** The sessions under way (soonest first, as served, at most [`SHOWN_MAX`]) and the next one to come. A next session
 *  that is also listed as under way is not shown twice. */
export function shown(r: DropIns): Shown {
  const now = r.current.slice(0, SHOWN_MAX);
  const next = r.next && !now.some((d) => d.id === r.next!.id) ? r.next : null;
  return { now, next, empty: now.length === 0 && next === null };
}

/** How many visitors a session takes: none when it takes any number. */
export const placesOf = (d: DropIn): number | null => (d.places !== null && d.places > 0 ? d.places : null);

/** The times a session is shown in: the agency's zone the server gave with the session, and the reader's own beside
 *  it (`yourTime`, the platform's words, with `{time}`); the document's own setting when the session names no zone.
 *  An agency that switched both times off (`dual_time: false`) shows the reader's time alone. */
export function timesFor(d: DropIn, doc: unknown, yourTime: string): ReturnType<typeof bothTimes> {
  const settings = (doc as { settings?: { dual_time?: unknown } } | null | undefined)?.settings;
  if (settings?.dual_time === false) return {};
  if (d.time_zone && yourTime.includes('{time}')) return { agency: d.time_zone, yourTime };
  return bothTimes(doc);
}
