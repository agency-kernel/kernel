// Formats: one entry per format name, the only place a value becomes display text. Each entry gives the text of a
// value (what native shows, what a CSV or a screen reader gets), the kind of web/native rendering it asks for, and a
// catalogue example. An unknown format, or a value a format cannot read, shows as plain text: never an error.
import type { FormatName, ToneName } from './names.ts';
import { toneFor } from './tones.ts';
import { hoursText } from '../durations.ts';
import { minutesText } from '../minutes.ts';
import { scaledNumber } from '../scaled.ts';

export type FormatOptions = {
  /** The record's own time zone (a session's `time_zone`): instants show as wall times there, else in the reader's
   * zone; never in UTC (G19). An unknown zone is the reader's. */
  zone?: string;
  /** ISO 4217 code the tenant declares (`doc.settings.currency`). Without one, `currency` shows a plain number. */
  currency?: string;
  /** Value -> tone map of a pill (config, never code). */
  tones?: Record<string, string>;
  /** The steps of a `steps` value, in order (config, G25): each step's key in the value, its label and icon. */
  steps?: readonly StepConfig[];
  /** Reference instant of `when` (tests); defaults to the current time. */
  now?: Date;
  /** The agency's time zone (`tenant.time_zone`), given when its tenant shows both times (k-timezone-badge): an
   * instant with no zone of its own shows there, and a reader whose clock differs at that instant also gets their own
   * time (`yourTime`). Absent: the reader's zone alone, as before. */
  agency?: string;
  /** The reader's own zone (tests); defaults to the browser's. */
  reader?: string;
  /** The platform's words for the reader's time, `{time}` filled (`runtime.your_time`, "{time} your time"). Without
   * it no second time is shown: formats hold no words of their own. */
  yourTime?: string;
};

/** One configured step of a `steps` value (G25): its key in the value, its label, an icon registry name. */
export type StepConfig = { key: string; label: string; icon?: string };
/** A step of a value, resolved: met when the value says so. */
export type Step = StepConfig & { met: boolean };

/** How a renderer draws a formatted value beyond its text. */
export type FormatRender = 'text' | 'pill' | 'check' | 'progress' | 'mailto' | 'tel' | 'steps' | 'chips' | 'timeline' | 'counter' | 'avatar';

export type FormatEntry = {
  render: FormatRender;
  text: (v: unknown, locale: string, o: FormatOptions) => string;
  /** A value for the catalogue (and tests): what this format is for. */
  example: unknown;
};

const EMPTY = '—';
const num = (v: unknown): number | null => {
  const n = typeof v === 'number' ? v : typeof v === 'string' && v.trim() !== '' ? Number(v) : NaN;
  return Number.isFinite(n) ? n : null;
};
const date = (v: unknown): Date | null => {
  if (!(typeof v === 'string' || typeof v === 'number' || v instanceof Date)) return null;
  const d = new Date(v as string);
  return Number.isNaN(d.getTime()) ? null : d;
};
/** The two ends of a span (`{ from, to }` or `[from, to]`), else null. */
const endsOf = (v: unknown): { from: unknown; to: unknown } | null => {
  if (Array.isArray(v)) return { from: v[0], to: v[1] };
  const o = obj(v);
  return o ? { from: o.from, to: o.to } : null;
};
/** One end of a date span with its year: a calendar date (`YYYY-MM-DD`) that day in any zone, an instant its day in the
 *  zone; empty or not a date, null. */
const spanDay = (v: unknown, l: string, o: FormatOptions): string | null => {
  if (v === null || v === undefined || v === '') return null;
  const cal = /^\d{4}-\d{2}-\d{2}$/.test(String(v));
  const d = date(v);
  if (!d) return null;
  return new Intl.DateTimeFormat(l, { day: 'numeric', month: 'short', year: 'numeric', timeZone: cal ? 'UTC' : shownZone(o) }).format(d);
};
/** How far `now` has gone through a date span (G-PCC-PW4): 0 before it starts, 1 once it has ended, the fraction
 *  between; null without both ends or with an end before the start. A calendar end date counts as its whole day. A
 *  span of calendar dates names days, not instants: `now` is read as the wall clock in `zone` (the record's, else the
 *  reader's), so the span starts at that zone's midnight (#165). */
export function elapsedOf(v: unknown, now: Date = new Date(), zone?: string): number | null {
  const e = endsOf(v);
  const [a, b] = [date(e?.from), date(e?.to)];
  if (!a || !b) return null;
  const calendar = /^\d{4}-\d{2}-\d{2}$/.test(String(e!.to));
  const end = calendar ? b.getTime() + 86_400_000 : b.getTime();
  if (end <= a.getTime()) return null;
  const at = calendar ? wallClock(now, zone) : now.getTime();
  return Math.min(1, Math.max(0, (at - a.getTime()) / (end - a.getTime())));
}
/** An instant's wall-clock time in a zone, written as if it were UTC: comparable with a calendar date read at UTC
 *  midnight. Without a zone Intl knows, the reader's own zone. */
function wallClock(now: Date, zone: string | undefined): number {
  const p = Object.fromEntries(
    new Intl.DateTimeFormat('en-CA', { timeZone: knownZone(zone), hourCycle: 'h23', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit' })
      .formatToParts(now)
      .map((x) => [x.type, x.value]),
  );
  return Date.UTC(Number(p.year), Number(p.month) - 1, Number(p.day), Number(p.hour), Number(p.minute), Number(p.second));
}
/** A number format, or the plain text when the value is not a number. */
const numeric = (f: (n: number, locale: string, o: FormatOptions) => string) => (v: unknown, locale: string, o: FormatOptions) => {
  const n = num(v);
  return n === null ? plain(v) : f(n, locale, o);
};
/** A zone Intl knows, else undefined (the reader's own). */
function knownZone(zone: string | undefined): string | undefined {
  if (!zone) return undefined;
  try {
    new Intl.DateTimeFormat('en', { timeZone: zone });
    return zone;
  } catch {
    return undefined;
  }
}
/** The zone an instant shows in: the record's, else the agency's when its tenant shows both times, else the reader's
 *  (undefined: never UTC). */
function shownZone(o: FormatOptions): string | undefined {
  return knownZone(o.zone) ?? (o.yourTime ? knownZone(o.agency) : undefined);
}
/** The reader's own time of an instant, worded, when their clock differs from the shown zone's at that instant (an
 *  overseas reader, or the weeks when only one side is on summer time); with their weekday when their day differs.
 *  Empty when the tenant shows one time, or the clocks agree. */
function alsoYours(d: Date, locale: string, o: FormatOptions): string {
  const shown = shownZone(o);
  if (!o.yourTime || !shown || !o.agency) return '';
  const reader = knownZone(o.reader) ?? Intl.DateTimeFormat().resolvedOptions().timeZone;
  const a = wallClock(d, shown);
  const b = wallClock(d, reader);
  if (a === b) return '';
  const sameDay = Math.floor(a / 86_400_000) === Math.floor(b / 86_400_000);
  const t = new Intl.DateTimeFormat(locale, { ...(sameDay ? {} : { weekday: 'short' }), hour: '2-digit', minute: '2-digit', timeZone: reader }).format(d);
  return ` (${o.yourTime.replace('{time}', t)})`;
}
/** An instant as a wall time in the record's zone, else the agency's or the reader's (never UTC), and the reader's
 *  own time when it differs (alsoYours). */
const dated = (opts: Intl.DateTimeFormatOptions) => (v: unknown, locale: string, o: FormatOptions) => {
  const d = date(v);
  if (!d) return plain(v);
  const timeZone = shownZone(o);
  // a date-only format shows the agency's day alone: the reader's time belongs to formats that show a time
  return new Intl.DateTimeFormat(locale, { ...opts, timeZone }).format(d) + (opts.hour ? alsoYours(d, locale, o) : '');
};
/** A day in digits, the locale's order (G-PCA-12). */
const NUMERIC_DAY: Intl.DateTimeFormatOptions = { day: '2-digit', month: '2-digit', year: 'numeric' };
/** A day in words, with its weekday and year (G-PCB-20). */
const LONG_DAY: Intl.DateTimeFormatOptions = { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' };
const obj = (v: unknown): Record<string, unknown> | null => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null);
const str = (v: unknown): string | undefined => (typeof v === 'string' && v.trim() !== '' ? v : undefined);

/** The text of a value with no format: lists joined, booleans as marks, a labelled item (`{id, label}`) as its label,
 *  other objects never as `[object Object]`. */
function plain(v: unknown): string {
  if (Array.isArray(v)) return v.map(plain).join(', ');
  if (typeof v === 'boolean') return v ? '✓' : '✗';
  if (v && typeof v === 'object') return Object.hasOwn(v, 'label') ? itemLabel(v) : '';
  return String(v);
}

/** An item of a list of references (`{id, label}`, G-PCA-6 `list_labels`): its label; a dash for one the reader may
 *  not see (a null label) or one with no text. A bare string is its own label. */
function itemLabel(v: unknown): string {
  if (typeof v === 'string') return str(v) ?? EMPTY;
  const o = obj(v);
  return str(o?.label) ?? EMPTY;
}

/** The labels of a list of references (G-PCA-8), in the list's order; null when the value is not a list. */
export function labelsOf(v: unknown): string[] | null {
  return Array.isArray(v) ? v.map(itemLabel) : null;
}

function personName(v: unknown): string {
  const o = obj(v);
  if (!o) return plain(v);
  return str(o.display_name) ?? str(o.name) ?? ([str(o.first_name), str(o.last_name)].filter(Boolean).join(' ') || '');
}

export const FORMATS: Readonly<Record<FormatName, FormatEntry>> = {
  text: { render: 'text', text: (v) => plain(v), example: 'Text' },
  number: { render: 'text', text: numeric((n, l) => new Intl.NumberFormat(l, { maximumFractionDigits: 2 }).format(n)), example: 1234.5 },
  integer: { render: 'text', text: numeric((n, l) => new Intl.NumberFormat(l, { maximumFractionDigits: 0 }).format(n)), example: 42 },
  count: { render: 'text', text: numeric((n, l) => new Intl.NumberFormat(l, { maximumFractionDigits: 0 }).format(n)), example: 12 },
  // Two numbers: [part, whole] or { part, whole }.
  ratio: {
    render: 'text',
    text: (v, l) => {
      const o = obj(v);
      const [a, b] = Array.isArray(v) ? [num(v[0]), num(v[1])] : o ? [num(o.part), num(o.whole)] : [null, null];
      if (a === null || b === null) return plain(v);
      const f = new Intl.NumberFormat(l, { maximumFractionDigits: 2 });
      return `${f.format(a)} / ${f.format(b)}`;
    },
    example: [3, 5],
  },
  percent: { render: 'text', text: numeric((n, l) => new Intl.NumberFormat(l, { style: 'percent' }).format(n)), example: 0.25 },
  // A share from 0 to 1, clamped.
  progress: { render: 'progress', text: numeric((n, l) => new Intl.NumberFormat(l, { style: 'percent' }).format(Math.min(1, Math.max(0, n)))), example: 0.6 },
  hours: { render: 'text', text: numeric((n, l) => `${new Intl.NumberFormat(l, { maximumFractionDigits: 1 }).format(n)} h`), example: 1.5 },
  /** A number of hours in hours and minutes, in the locale's words (12.5 reads `12 h 30 min`), to the minute. */
  duration: { render: 'text', text: numeric((n, l) => hoursText(n, l)), example: 12.5 },
  // The tenant's declared currency; with none declared, a plain number (never a guessed symbol).
  currency: {
    render: 'text',
    text: numeric((n, l, o) =>
      o.currency && /^[A-Z]{3}$/.test(o.currency)
        ? new Intl.NumberFormat(l, { style: 'currency', currency: o.currency }).format(n)
        : new Intl.NumberFormat(l, { minimumFractionDigits: 2, maximumFractionDigits: 2 }).format(n),
    ),
    example: 1250,
  },
  /** An integer of cents (G63) in the tenant's currency with two decimals, locale separators (12345 reads 123.45);
   *  without a declared currency, the number with two decimals. A value that is not a whole number is plain text. */
  money_cents: {
    render: 'text',
    text: (v, l, o) => {
      const n = scaledNumber(v);
      if (n === null) return plain(v);
      return o.currency && /^[A-Z]{3}$/.test(o.currency)
        ? new Intl.NumberFormat(l, { style: 'currency', currency: o.currency, minimumFractionDigits: 2, maximumFractionDigits: 2 }).format(n)
        : new Intl.NumberFormat(l, { minimumFractionDigits: 2, maximumFractionDigits: 2 }).format(n);
    },
    example: 125050,
  },
  /** An integer of hundredths (G63) as a decimal (150 reads 1.5), locale separators; else plain text. */
  hundredths: { render: 'text', text: (v, l) => { const n = scaledNumber(v); return n === null ? plain(v) : new Intl.NumberFormat(l, { maximumFractionDigits: 2 }).format(n); }, example: 150 },
  // Instants in the record's zone, else the reader's (G19); never UTC.
  datetime: { render: 'text', text: dated({ weekday: 'short', day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' }), example: '2026-12-01T09:30:00Z' },
  'datetime-short': { render: 'text', text: dated({ weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' }), example: '2026-12-01T09:30:00Z' },
  time: { render: 'text', text: dated({ hour: '2-digit', minute: '2-digit' }), example: '2026-12-01T09:30:00Z' },
  // A calendar date (`YYYY-MM-DD`) names no instant: shown as that date in any zone. An instant: its day in the zone.
  date: {
    render: 'text',
    text: (v, l, o) =>
      /^\d{4}-\d{2}-\d{2}$/.test(String(v))
        ? new Intl.DateTimeFormat(l, { weekday: 'short', day: 'numeric', month: 'short', timeZone: 'UTC' }).format(new Date(String(v)))
        : dated({ weekday: 'short', day: 'numeric', month: 'short' })(v, l, o),
    example: '2026-12-01',
  },
  /** A date in digits, in the locale's order (G-PCA-12): `18/12/2026` in fr, `12/18/2026` in en; no weekday, the
   *  year always shown. A calendar date (`YYYY-MM-DD`) is that date in any zone; an instant, its day in the zone. */
  'date-numeric': {
    render: 'text',
    text: (v, l, o) =>
      /^\d{4}-\d{2}-\d{2}$/.test(String(v))
        ? new Intl.DateTimeFormat(l, { ...NUMERIC_DAY, timeZone: 'UTC' }).format(new Date(String(v)))
        : dated(NUMERIC_DAY)(v, l, o),
    example: '2026-12-01',
  },
  /** An instant in digits with its wall time (G-PCA-12): `01/12/2026 10:30` in fr, in the record's zone. */
  'datetime-numeric': { render: 'text', text: dated({ ...NUMERIC_DAY, hour: '2-digit', minute: '2-digit' }), example: '2026-12-01T09:30:00Z' },
  // An instant as people say it: the time alone today, the date and time otherwise (the record's zone, else the
  // agency's when its tenant shows both times, else the reader's), and the reader's own time when it differs.
  when: {
    render: 'text',
    text: (v, l, o) => {
      const d = date(v);
      if (!d) return plain(v);
      const now = o.now ?? new Date();
      const timeZone = shownZone(o);
      const day = (x: Date) => new Intl.DateTimeFormat('en-CA', { year: 'numeric', month: '2-digit', day: '2-digit', timeZone }).format(x);
      const opts: Intl.DateTimeFormatOptions = day(d) === day(now) ? { hour: '2-digit', minute: '2-digit' } : { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' };
      return new Intl.DateTimeFormat(l, { ...opts, timeZone }).format(d) + alsoYours(d, l, o);
    },
    example: '2026-12-01T09:30:00Z',
  },
  pill: { render: 'pill', text: (v) => plain(v), example: 'On track' },
  badge: { render: 'pill', text: (v) => plain(v), example: 'On track' },
  check: { render: 'check', text: (v) => (v ? '✓' : '○'), example: true },
  // A person: a name, or a record with display_name, name or first and last names.
  person: { render: 'text', text: personName, example: { first_name: 'Sam', last_name: 'Sample' } },
  // A way to reach someone: name, email and phone, whichever are present.
  contact: {
    render: 'text',
    text: (v) => {
      const o = obj(v);
      if (!o) return plain(v);
      return [personName(o) || undefined, str(o.email), str(o.phone)].filter(Boolean).join(' · ');
    },
    example: { name: 'Sam Sample', email: 'sam@example.test', phone: '+1 555 0100' },
  },
  email: { render: 'mailto', text: (v) => plain(v), example: 'sam@example.test' },
  phone: { render: 'tel', text: (v) => plain(v), example: '+1 555 0100' },
  /** A position in a ranking (block B2): `#1`, `#2`…; a value that is not a whole number of at least 1 shows as plain text. */
  rank: { render: 'text', text: (v) => { const n = num(v); return n !== null && Number.isInteger(n) && n >= 1 ? `#${n}` : plain(v); }, example: 1 },
  /** A range over two numbers (G-PCB-3), `{ from, to, unit }` or `[from, to]`: `11–16 years`; one end alone `≥ 11` or
   *  `≤ 16`; both empty is a dash. A column builds it from its field and `range.to` (see `columnValue`). */
  range: {
    render: 'text',
    text: (v, l) => {
      const o = obj(v);
      const [a, b, unit] = Array.isArray(v) ? [v[0], v[1], undefined] : o ? [o.from, o.to, str(o.unit)] : [undefined, undefined, undefined];
      if (!Array.isArray(v) && !o) return plain(v);
      const f = new Intl.NumberFormat(l, { maximumFractionDigits: 2 });
      const [x, y] = [num(a), num(b)];
      const body = x !== null && y !== null ? (x === y ? f.format(x) : `${f.format(x)}–${f.format(y)}`) : x !== null ? `≥ ${f.format(x)}` : y !== null ? `≤ ${f.format(y)}` : null;
      return body === null ? EMPTY : unit ? `${body} ${unit}` : body;
    },
    example: { from: 11, to: 16, unit: 'years' },
  },
  /** A span of two dates (G-PCC-PW4), `{ from, to }` or `[from, to]`: `1 Sep 2026 – 5 Jul 2027`; one end alone
   *  `1 Sep 2026 –` or `– 5 Jul 2027`; both empty is a dash. A column builds it from its field and `range.to` (see
   *  `columnValue`). Web draws the start, a bar with today's place on it (`elapsedOf`), then the end; native this text. */
  date_range: {
    render: 'timeline',
    text: (v, l, o) => {
      const e = endsOf(v);
      if (!e) return plain(v);
      const [a, b] = [spanDay(e.from, l, o), spanDay(e.to, l, o)];
      return a && b ? `${a} – ${b}` : a ? `${a} –` : b ? `– ${b}` : EMPTY;
    },
    example: { from: '2026-09-01', to: '2027-07-05' },
  },
  /** A session's start with its time range (G-PCB-20), `{ from, to }` of two instants: the long date of the start, then
   *  both wall times in the record's zone (`Monday 23 November 2026, 17:00 – 18:00`); an end on another day shows its
   *  date too; no end, the start alone; only an end, a dash then the end's date and time (as `date_range`); both
   *  empty, a dash. A column builds it from its field and `range.to`. */
  datetime_span: {
    render: 'text',
    text: (v, l, o) => {
      const e = endsOf(v);
      if (!e) return plain(v);
      const [a, b] = [date(e.from), date(e.to)];
      const timeZone = shownZone(o);
      const day = (x: Date) => new Intl.DateTimeFormat(l, { ...LONG_DAY, timeZone }).format(x);
      const time = (x: Date) => new Intl.DateTimeFormat(l, { hour: '2-digit', minute: '2-digit', timeZone }).format(x);
      if (!a) return b ? `– ${day(b)}, ${time(b)}${alsoYours(b, l, o)}` : EMPTY;
      if (!b) return `${day(a)}, ${time(a)}${alsoYours(a, l, o)}`;
      // the reader's own time is the start's: one second time per span
      return (day(a) === day(b) ? `${day(a)}, ${time(a)} – ${time(b)}` : `${day(a)}, ${time(a)} – ${day(b)}, ${time(b)}`) + alsoYours(a, l, o);
    },
    example: { from: '2026-11-23T16:00:00Z', to: '2026-11-23T17:00:00Z' },
  },
  /** A list of references (`[{id, label}]`, G-PCA-8): each item's label in order, a dash for one the reader may not see
   *  (`Maths, —, Physics`). Web draws one chip per item; native draws this text. An empty list is a dash. */
  labels: {
    render: 'chips',
    text: (v) => {
      const l = labelsOf(v);
      return l === null ? plain(v) : l.length ? l.join(', ') : EMPTY;
    },
    example: [{ id: 'a1', label: 'Maths' }, { id: 'b2', label: null }, { id: 'c3', label: 'Physics' }],
  },
  /** Minutes after local midnight (G62) as a 24-hour `HH:MM` (1050 reads 17:30, 1440 the end of the day 24:00); a
   *  value that is not a whole minute of the day shows as plain text. */
  minutes: { render: 'text', text: (v) => minutesText(v) ?? plain(v), example: 1050 },
  /** A row's steps (onboarding, G25), done or not: `1/3 · Email ✓ · Contract ○ · Photo ○`. See `stepsOf`.
   *  Web draws one icon per step with this text as the accessible name; native draws this text only, no icons. */
  steps: {
    render: 'steps',
    text: (v, _l, o) => {
      const s = stepsOf(v, o);
      if (!s) return plain(v);
      return [`${s.filter((x) => x.met).length}/${s.length}`, ...s.map((x) => `${x.label} ${x.met ? '✓' : '○'}`)].join(' · ');
    },
    example: { email: true, contract: false, photo: false },
  },
  /** G-UIK-3: a count out of a total (`{ from: done, to: total }`, the column's `range.to` naming the total, or
   *  `[done, total]`): `2/5`, drawn as a pill, success when complete. See `counterOf`. */
  counter: {
    render: 'counter',
    text: (v, l) => {
      const c = counterOf(v);
      if (!c) return plain(v);
      const f = new Intl.NumberFormat(l, { maximumFractionDigits: 0 });
      return `${f.format(c.n)}/${f.format(c.of)}`;
    },
    example: { from: 2, to: 5 },
  },
  /** G-UIK-3: a person's name (or a record's name) after a letter avatar: up to two initials on a category tone that
   *  the name always gets the same. The text is the name. See `avatarOf`. */
  avatar: { render: 'avatar', text: (v) => personName(v) || plain(v), example: 'Sam Sample' },
};

/**
 * The steps of a value (G25): a map of step key -> done (any truthy value is done) or a list of the keys done. With
 * configured steps, those steps in their order (a key the value lacks is not done; a key the config lacks is not
 * shown); without, the map's own keys as labels. Null when the value is neither (then it shows as plain text).
 */
export function stepsOf(v: unknown, o: FormatOptions = {}): Step[] | null {
  const list = Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : null;
  const map = obj(v);
  if (!list && !map) return null;
  const isMet = (key: string) => (list ? list.includes(key) : Object.hasOwn(map!, key) && !!map![key]);
  const config = o.steps?.length ? o.steps : map ? Object.keys(map).map((key) => ({ key, label: key })) : list!.map((key) => ({ key, label: key }));
  return config.map((s) => ({ ...s, met: isMet(s.key) }));
}

/** A counter value's count and total (G-UIK-3), else null (either is missing or not a number). */
export function counterOf(v: unknown): { n: number; of: number } | null {
  const e = endsOf(v);
  if (!e) return null;
  const [n, of] = [num(e.from), num(e.to)];
  return n === null || of === null ? null : { n, of };
}

/** A counter's tone (G-UIK-3): success once complete, info while under way, neutral at zero (or out of zero). */
export function counterTone(c: { n: number; of: number }): 'success' | 'info' | 'neutral' {
  return c.of > 0 && c.n >= c.of ? 'success' : c.n > 0 ? 'info' : 'neutral';
}

/** A letter avatar's initials (the first letters of the first two words, upper case) and its tone: one of the eight
 *  category tones, picked from the text so the same name always gets the same one. Empty text: null. */
export function avatarOf(text: string, locale?: string): { initials: string; tone: ToneName } | null {
  const words = text.trim().split(/\s+/).filter(Boolean);
  if (!words.length || text.trim() === EMPTY) return null;
  const initials = words.slice(0, 2).map((w) => [...w][0]).join('').toLocaleUpperCase(locale);
  let h = 0;
  for (const ch of text.trim()) h = (h * 31 + ch.codePointAt(0)!) >>> 0;
  return { initials, tone: `category.${(h % 8) + 1}` as ToneName };
}

/** The entry of a format name, or null for no format or an unknown one (then the value shows as plain text). */
export function formatOf(format: string | undefined): FormatEntry | null {
  return typeof format === 'string' && Object.hasOwn(FORMATS, format) ? FORMATS[format as FormatName] : null;
}

/** What a document gives the formats for both times (k-timezone-badge): the agency's zone and the words for the
 *  reader's time, when its tenant shows both (`doc.settings.time_zone`, `doc.settings.dual_time` not false, the
 *  platform string `runtime.your_time`). Nothing otherwise: one time, the reader's. */
export function bothTimes(doc: unknown): Pick<FormatOptions, 'agency' | 'yourTime'> {
  const d = doc as { settings?: { time_zone?: unknown; dual_time?: unknown }; strings?: Record<string, unknown> } | null | undefined;
  const zone = d?.settings?.time_zone;
  const words = d?.strings?.['runtime.your_time'];
  if (typeof zone !== 'string' || d?.settings?.dual_time === false || typeof words !== 'string' || !words.includes('{time}')) return {};
  return { agency: zone, yourTime: words };
}

/** The document with the agency's times the server gave (an entity's meta `times`) in its settings, which bothTimes
 *  reads; the same document when there are none. */
export function withTimes<D extends object>(doc: D, times: { zone?: unknown; both?: unknown } | null | undefined): D {
  if (!times || typeof times.zone !== 'string') return doc;
  const was = (doc as { settings?: Record<string, unknown> }).settings ?? {};
  return { ...doc, settings: { ...was, time_zone: times.zone, dual_time: times.both === true } };
}

/** A value with nothing to show: none, an empty or blank text, an empty list. A table cell's second line of such a
 *  value is left out, never drawn as `—` under the value (G-PCL-14), on the web and on native alike. */
export function blankValue(v: unknown): boolean {
  return v === undefined || v === null || (typeof v === 'string' && v.trim() === '') || (Array.isArray(v) && v.length === 0);
}

/**
 * The display text of a value: `—` when empty, the format's text, or plain text for an unknown format. The last
 * argument is the options, or (as callers before the registry pass it) the record's zone alone.
 */
export function formatValue(v: unknown, format: string | undefined, locale: string, options: FormatOptions | string = {}): string {
  if (v === null || v === undefined || v === '') return EMPTY;
  const o: FormatOptions = typeof options === 'string' ? { zone: options } : (options ?? {});
  const f = formatOf(format);
  try {
    return f ? f.text(v, locale, o) : plain(v);
  } catch {
    return plain(v); // a locale or option Intl refuses: the fallback rule, never a broken screen
  }
}

/** The tone of a pill value, from its value -> tone map. */
export function pillTone(v: unknown, o: FormatOptions): ToneName {
  return toneFor(o.tones, v);
}

// No `?`, `&`, `=`, `,` or `%` in an address: a record's value never adds recipients or pre-fills a mailto's fields.
const EMAIL = /^[^\s@<>()"?&=,%]+@[^\s@<>()"?&=,%]+\.[^\s@<>()"?&=,%]+$/;
const PHONE = /^\+?[0-9 ().-]{3,32}$/;

/** The link of an email or phone value (`mailto:`, `tel:`), or null when the value is not plainly one. */
export function formatHref(format: string | undefined, v: unknown): string | null {
  const f = formatOf(format);
  if (!f || typeof v !== 'string') return null;
  if (f.render === 'mailto') return EMAIL.test(v) ? `mailto:${v}` : null;
  if (f.render === 'tel') return PHONE.test(v) ? `tel:${v.replace(/[^+0-9]/g, '')}` : null;
  return null;
}
