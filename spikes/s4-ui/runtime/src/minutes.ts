// Minutes after local midnight (G62): an availability's or a proposal's `start_minute` and `end_minute` are integers
// of wall-clock minutes (DST-safe: the wall time is kept, as for series). Shown as a 24-hour `HH:MM`, entered through
// a time input that writes the integer back. One place for both ways, so a value read back is the value written.

/** The last minute of a day as a start (23:59); an end may also be `MINUTES_END_OF_DAY`. */
export const MINUTES_MAX = 1439;
/** The end of the day (`24:00`): the packs let an end minute reach it (an availability up to midnight). */
export const MINUTES_END_OF_DAY = 1440;

const p2 = (n: number) => String(n).padStart(2, '0');

/** `HH:MM` of a whole number of minutes from 0 to 1440 (1440 reads `24:00`), else null: a value that is not a time of
 *  day (negative, past the day, a fraction, not a number) is never turned into one. */
export function minutesText(v: unknown): string | null {
  const n = typeof v === 'number' ? v : typeof v === 'string' && /^-?\d+$/.test(v.trim()) ? Number(v) : NaN;
  if (!Number.isInteger(n) || n < 0 || n > MINUTES_END_OF_DAY) return null;
  return `${p2(Math.floor(n / 60))}:${p2(n % 60)}`;
}

/** The minutes of a typed or picked time: `HH:MM` (a time input may add `:SS`, ignored when zero), 00:00 to 23:59, or
 *  `24:00` for the end of the day. Empty is null (the field cleared); anything else is undefined (not a time yet). */
export function minutesOf(text: string): number | null | undefined {
  const t = text.trim();
  if (t === '') return null;
  const m = /^(\d{1,2}):(\d{2})(?::00(?:\.0+)?)?$/.exec(t);
  if (!m) return undefined;
  const h = Number(m[1]);
  const min = Number(m[2]);
  if (h === 24 && min === 0) return MINUTES_END_OF_DAY;
  if (h > 23 || min > 59) return undefined;
  return h * 60 + min;
}

/** What a typed time field holds: the minutes once the text reads as a time, null when cleared, else the text as typed
 *  (the server refuses it at the field, as it refuses text in a number box). Never the minutes typed before. */
export function minutesInput(text: string): number | null | string {
  const n = minutesOf(text);
  return n === undefined ? text : n;
}
