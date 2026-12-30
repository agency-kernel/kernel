// `notice@2` (fx-scr-banner): whether a banner bound to a record shows now, what it says, and when that changes next.
// Shared by the web and native renderers. The time is the server's: a phone whose clock is wrong shows it all the same.
import type { Row } from './api.ts';
import { interpolate } from './core.ts';
import { durationText } from './durations.ts';

type At = { field: string; minutes?: number };
export type TimedNotice = { label: string; when?: { field: string; is: (string | boolean | number)[] }; from?: At; until?: At };
const MINUTE = 60_000;

/** The instant a bound names on the record; null when the field is empty, unreadable or not a time. */
function instant(at: At, row: Row): number | null {
  const v = row[at.field];
  const t = typeof v === 'string' && v !== '' ? Date.parse(v) : NaN;
  return Number.isFinite(t) ? t + (at.minutes ?? 0) * MINUTE : null;
}

/** The time left in people's words, a minute begun counting whole: "25 minutes", "1 hour 5 minutes", "3 days". */
export function leftText(ms: number, locale: string): string {
  const min = Math.max(1, Math.ceil(ms / MINUTE));
  if (min >= 2 * 1440) return durationText(Math.floor(min / 1440), 'days', locale);
  const [h, m] = [Math.floor(min / 60), min % 60];
  return [h ? durationText(h, 'hours', locale) : '', m ? durationText(m, 'minutes', locale) : ''].filter(Boolean).join(' ');
}

/** What the banner says at `now` (null: nothing is drawn) and the instant to look again (null: only when the record is
 *  read again). `word` writes a field's value as the page's other blocks do. */
export function timedNotice(p: TimedNotice, row: Row | undefined, now: number, locale: string, word: (field: string, v: unknown) => string): { text: string | null; next: number | null } {
  const none = { text: null, next: null };
  if (!row) return none;
  if (p.when && !p.when.is.some((v) => v === row[p.when!.field])) return none;
  const from = p.from ? instant(p.from, row) : -Infinity;
  const until = p.until ? instant(p.until, row) : Infinity;
  if (from === null || until === null || now >= until || from >= until) return none;
  if (now < from) return { text: null, next: from };
  const values: Record<string, string> = {};
  for (const [, name] of p.label.matchAll(/\{(\w+)\}/g)) {
    if (name === 'left' && p.until) values.left = leftText(until - now, locale);
    else if (row[name] === undefined || row[name] === null || row[name] === '') return none; // no sentence with a hole
    else values[name] = word(name, row[name]);
  }
  const next = 'left' in values ? now + ((until - now) % MINUTE || MINUTE) : until;
  return { text: interpolate(p.label, values), next: Number.isFinite(next) ? next : null };
}
