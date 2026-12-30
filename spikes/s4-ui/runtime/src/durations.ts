// G-PCL-30: a duration setting (an `int` key with a `unit`) shown and entered in a unit people read. The stored value
// stays in the key's own unit; the reader sees 7 days for 10080 minutes and may type 2 hours for 120. Words come from
// the locale (Intl), so no string is added per unit.

export type DurationUnit = 'seconds' | 'minutes' | 'hours' | 'days';
const SECONDS: Record<DurationUnit, number> = { seconds: 1, minutes: 60, hours: 3600, days: 86400 };
const ORDER: DurationUnit[] = ['seconds', 'minutes', 'hours', 'days'];
const INTL: Record<DurationUnit, string> = { seconds: 'second', minutes: 'minute', hours: 'hour', days: 'day' };

export const isDurationUnit = (u: unknown): u is DurationUnit => typeof u === 'string' && u in SECONDS;

/** The units a key counting in `unit` may be entered in: its own and every larger one. */
export const unitsFrom = (unit: DurationUnit): DurationUnit[] => ORDER.slice(ORDER.indexOf(unit));

/** How many of `unit` one `shown` is (a whole number: `shown` is never smaller than `unit`). */
const factor = (shown: DurationUnit, unit: DurationUnit) => SECONDS[shown] / SECONDS[unit];

/** A stored value as people read it: the largest unit it is a whole number of (10080 minutes: 7 days; 90: 90
 *  minutes); zero and anything not a whole number stay in the key's unit. */
export function readable(value: number, unit: DurationUnit): { amount: number; unit: DurationUnit } {
  if (!Number.isInteger(value) || value === 0) return { amount: value, unit };
  for (const u of [...unitsFrom(unit)].reverse()) if (value % factor(u, unit) === 0) return { amount: value / factor(u, unit), unit: u };
  return { amount: value, unit };
}

/** What is stored for `amount` of `shown`, in the key's `unit`; a fractional result is rounded (never sent as
 *  a fraction: the key is an `int`). */
export const stored = (amount: number, shown: DurationUnit, unit: DurationUnit) => Math.round(amount * factor(shown, unit));

/** `amount` `unit` in the reader's words ("7 days", "1 hour"). */
export function durationText(amount: number, unit: DurationUnit, locale: string): string {
  try {
    return new Intl.NumberFormat(locale, { style: 'unit', unit: INTL[unit], unitDisplay: 'long' }).format(amount);
  } catch {
    return `${amount} ${unit}`;
  }
}

/** A stored value in the reader's words, in its readable unit. */
export const storedText = (value: number, unit: DurationUnit, locale: string) => {
  const r = readable(value, unit);
  return durationText(r.amount, r.unit, locale);
};

/** The unit's name alone, as the locale words it for several (a choice in a unit picker: "days"). */
export function unitName(unit: DurationUnit, locale: string): string {
  try {
    const parts = new Intl.NumberFormat(locale, { style: 'unit', unit: INTL[unit], unitDisplay: 'long' }).formatToParts(2);
    return parts.filter((p) => p.type === 'unit').map((p) => p.value).join('').trim() || unit;
  } catch {
    return unit;
  }
}

/** A number of hours to the minute, in the locale's short words: "12 h 30 min", "45 min", "2 h"; none is "0 min". */
export function hoursText(hours: number, locale: string): string {
  const all = Math.round(Math.abs(hours) * 60);
  const [h, m] = [Math.floor(all / 60), all % 60];
  const part = (n: number, unit: 'hour' | 'minute') => new Intl.NumberFormat(locale, { style: 'unit', unit, unitDisplay: 'short' }).format(n);
  const words = [h > 0 && part(h, 'hour'), (m > 0 || h === 0) && part(m, 'minute')].filter(Boolean).join(' ');
  return hours < 0 && all > 0 ? `-${words}` : words;
}
