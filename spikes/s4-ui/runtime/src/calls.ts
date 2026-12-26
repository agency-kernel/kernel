// What a form posting to a declared module route shows and sends (`route-form@1`, `@2`). Pure: the block renders it.
import type { CallInput, CheckTone, DocCall } from '@s4/schema';
import { minutesInput } from './minutes.ts';
import { evalArgs } from './core.ts';

type Values = Record<string, string>;

/** The inputs shown now: those the page lays out (all when it names none), each only while its `only_if` holds. */
export function shownInputs(decl: DocCall, layout: string[] | undefined, values: Values): CallInput[] {
  const pick = layout ? layout.map((n) => decl.input.find((i) => i.name === n)).filter((i): i is CallInput => !!i) : decl.input;
  return pick.filter((i) => !i.only_if || holds(i.only_if, values));
}

/** The request body: every shown input with a value, typed as the route reads it (an int as a number, a time with
 * seconds, a time of day as its minutes, a list as an array). An emptied input is left out: the route keeps what is
 * stored. A time of day that does not read as one goes as typed, and the route refuses it at the input. */
export function bodyOf(inputs: CallInput[], values: Values): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const i of inputs) {
    const v = (values[i.name] ?? '').trim();
    if (v === '') continue;
    out[i.name] = i.widget === 'minutes' ? minutesInput(v) : i.type === 'int' ? Number(v) : i.type === 'time' && /^\d{2}:\d{2}$/.test(v) ? `${v}:00` : i.type === 'datetime' ? instant(v) : i.type === 'list' ? v.split(',').map((x) => x.trim()).filter(Boolean) : v;
  }
  return out;
}


/** A path argument: one id-shaped segment. Anything else (empty, `.`, `..`, a slash, an encoded one) could name
 * another route once the URL is parsed, so it is never sent. */
const SEGMENT = /^[A-Za-z0-9_-]+$/;

/** The route's path with each `{name}` filled from `args`, or null when any is missing or not one plain segment. */
export function callPath(path: string, args: Record<string, string>): string | null {
  let ok = true;
  const out = path.replace(/\{([a-z_]+)\}/g, (_, k) => {
    const v = args[k];
    if (typeof v !== 'string' || !SEGMENT.test(v)) ok = false;
    return ok ? v : '';
  });
  return ok ? out : null;
}

/** A local date and time (`datetime-local`, read in the browser's zone) as the instant the route reads. */
function instant(v: string): string {
  const d = new Date(v);
  return Number.isNaN(d.getTime()) ? v : d.toISOString();
}

/** Every required input shown has a value: only then is a write worth previewing. */
export function complete(inputs: CallInput[], values: Values): boolean {
  return inputs.every((i) => !i.required || (values[i.name] ?? '').trim() !== '');
}

/** What a write makes or changes, from its answer's `affects` list: how many, and the first and last starts. An entry
 * the route refused (`outcome`, a route that takes several records) is not one of them. */
export function summaryOf(decl: DocCall, answer: any): { count: number; first: string | null; last: string | null } | null {
  const all = decl.affects ? answer?.[decl.affects] : null;
  if (!Array.isArray(all)) return null;
  const items = all.filter((x) => x?.outcome !== 'refused');
  const starts = items.map((x) => (x && typeof x.starts_at === 'string' ? x.starts_at : null)).filter((x): x is string => !!x).sort();
  return { count: items.length, first: starts[0] ?? null, last: starts.at(-1) ?? null };
}

export type Conflict = { id: string; on: string[]; starts_at: string | null; ends_at: string | null };
/**
 * The clashes a write would make: the visible ones (each with what it clashes on and when) and a count of the others,
 * of which nothing else is known. Read from the call's conflict refusal, or from a preview's answer carrying the same
 * two keys. Null when the answer is about something else.
 */
export function conflictsOf(decl: DocCall, from: { code?: string; params?: any } | null | undefined): { visible: Conflict[]; hidden: number } | null {
  if (!decl.conflicts || !from) return null;
  const p = from.code !== undefined ? (from.code === decl.conflicts ? from.params : null) : from.params;
  if (!p || (!Array.isArray(p.conflicts) && p.hidden === undefined)) return null;
  const str = (v: unknown) => (typeof v === 'string' ? v : null);
  const visible = (Array.isArray(p.conflicts) ? p.conflicts : [])
    .filter((c: any) => c && typeof c.id === 'string')
    .map((c: any) => ({ id: c.id, on: Array.isArray(c.on) ? c.on.map(String) : [], starts_at: str(c.starts_at), ends_at: str(c.ends_at) }));
  const hidden = Math.max(0, Number(p.hidden ?? 0) || 0);
  return visible.length || hidden ? { visible, hidden } : null;
}

export type Check = { input: string; state: string; tone: CheckTone; params: Record<string, string> };
const holds = (when: Record<string, string[]>, values: Values) => Object.entries(when).every(([k, vs]) => vs.includes(values[k] ?? ''));

/**
 * What a preview says of each input beside refusing it (G-PCB-13): the answer's `checks`, by input, as a state the call
 * declares with its tone: `state` as answered, or for a room `fits` and `too_small` from its `fits`. A state the call does
 * not declare is not shown. After them, the shown inputs the write should have and has not (`expected`, state `missing`).
 * Nothing here stops a save.
 */
export function checksOf(decl: DocCall, answer: any, shown: CallInput[], values: Values): Check[] {
  const out: Check[] = [];
  const of = answer?.checks;
  for (const [input, c] of Object.entries<any>(of && typeof of === 'object' && !Array.isArray(of) ? of : {})) {
    if (!c || typeof c !== 'object') continue;
    const state = typeof c.state === 'string' ? c.state : typeof c.fits === 'boolean' ? (c.fits ? 'fits' : 'too_small') : '';
    if (!decl.checks || !Object.hasOwn(decl.checks, state)) continue;
    const params = Object.fromEntries(Object.entries(c).filter(([, v]) => typeof v === 'string' || typeof v === 'number').map(([k, v]) => [k, String(v)]));
    out.push({ input, state, tone: decl.checks[state], params });
  }
  for (const i of shown) if (i.expected && holds(i.expected, values) && !(values[i.name] ?? '').trim()) out.push({ input: i.name, state: 'missing', tone: 'warning', params: {} });
  return out;
}

/** What a row offers in a picker: the column's text, in the reader's language where it holds one per language. */
export function optionLabel(row: Record<string, unknown>, column: string, locale: string): string {
  const v = row[column];
  const by = v && typeof v === 'object' ? (v as Record<string, unknown>) : null;
  const own = by ? (by[locale] ?? by[locale.split('-')[0]] ?? Object.values(by)[0]) : v;
  return String(own ?? row.id ?? '');
}

/** A form with fixed inputs (`values` of route-form@2, G56): what it shows and what it sends. A fixed input is never
 * shown (the form cannot change it) and is sent with every preview and write when it has a value; `only_if` reads it
 * like any value, so a kind fixed by the page shows that kind's inputs only. */
export function fixedForm(decl: DocCall, layout: string[] | undefined, values: Values, fixed: Values): { shown: CallInput[]; body: Record<string, unknown>; ready: boolean } {
  const all = { ...values, ...fixed };
  const isFixed = (n: string) => Object.hasOwn(fixed, n);
  const shown = shownInputs(decl, layout, all).filter((i) => !isFixed(i.name));
  // a fixed minutes value is what a record holds, whole minutes, sent as its number (rev8 #447); one the page writes
  // as a time of day goes through the time widget, and anything else as text the route refuses (rev5 #461)
  const whole = (n: string) => /^\d+$/.test(String(fixed[n] ?? '').trim());
  const sent = decl.input.filter((i) => isFixed(i.name)).map((i) => (i.widget === 'minutes' && whole(i.name) ? { ...i, widget: undefined } : i));
  return { shown, body: { ...bodyOf(shown, all), ...bodyOf(sent, fixed) }, ready: complete(shown, all) && complete(sent, fixed) };
}

/** route-form@3's `consent` (kmob #147), read from the page: `readable` with the version and its text's address, or
 *  not readable when either is missing (the form then posts nothing). */
export type Consent = { input: string; readable: true; version: string; url: string } | { input: string; readable: false };
export function consentOf(c: { input: string; version: string; url: string } | undefined, scope: Record<string, unknown>): Consent | null {
  if (!c) return null;
  const { version, url } = evalArgs({ version: c.version, url: c.url }, scope);
  return version.trim() && /^https:\/\/[^\s"<>\\]+$/.test(url.trim()) ? { input: c.input, readable: true, version: version.trim(), url: url.trim() } : { input: c.input, readable: false };
}

/** A form with a consent: its input is never shown, and it is sent (with the version) only once the person ticked it;
 *  until then the form is not ready, and an unreadable consent never is. */
export function consentForm(decl: DocCall, layout: string[] | undefined, values: Values, fixed: Values, consent: Consent | null, ticked: boolean): { shown: CallInput[]; body: Record<string, unknown>; ready: boolean } {
  if (!consent) return fixedForm(decl, layout, values, fixed);
  const f = fixedForm(decl, layout, values, { ...fixed, [consent.input]: consent.readable ? consent.version : '' });
  if (consent.readable && ticked) return f;
  const { [consent.input]: _, ...body } = f.body;
  return { shown: f.shown, body, ready: false };
}

const pad = (n: number) => String(n).padStart(2, '0');
/** `v` as the input `i` shows it, or null when it could not hold it (an address is typed by anyone). */
function startOf(i: CallInput, v: string): string | null {
  const day = (d: string) => !Number.isNaN(Date.parse(`${d}T00:00:00Z`)) && new Date(`${d}T00:00:00Z`).toISOString().startsWith(d);
  const time = /^([01]\d|2[0-3]):[0-5]\d(:[0-5]\d(\.\d+)?)?$/;
  if (i.type === 'text') return v;
  if (i.type === 'choice') return i.options?.includes(v) ? v : null;
  if (i.type === 'date') return /^\d{4}-\d{2}-\d{2}$/.test(v) && day(v) ? v : null;
  if (i.type === 'time' || i.widget === 'minutes') return time.test(v) ? v.slice(0, 5) : null;
  if (i.type === 'int') return /^-?\d{1,15}$/.test(v) ? v : null;
  if (i.type !== 'datetime') return null; // picked from records: never from an address
  const [d, t = ''] = v.split('T');
  if (!/^\d{4}-\d{2}-\d{2}$/.test(d) || !day(d)) return null;
  if (time.test(t)) return `${d}T${t.slice(0, 5)}`;
  // an instant: shown in the zone the input is read in
  const at = new Date(v);
  if (!/(Z|[+-]\d{2}:\d{2})$/.test(t) || Number.isNaN(at.getTime())) return null;
  return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}T${pad(at.getHours())}:${pad(at.getMinutes())}`;
}

/** What a form starts with: the first option of each required choice, then the page's `start_values` (route-form@2,
 * G-PCW-12) for the inputs it lays out and does not fix, each only when the input can hold it. */
export function startValues(decl: DocCall, layout: string[] | undefined, start: Values = {}, fixed: Values = {}): Values {
  const out: Values = Object.fromEntries(decl.input.filter((i) => i.type === 'choice' && i.required && i.options?.length).map((i) => [i.name, i.options![0]]));
  for (const i of decl.input) {
    if (!Object.hasOwn(start, i.name) || Object.hasOwn(fixed, i.name) || (layout && !layout.includes(i.name))) continue;
    const v = start[i.name].trim() && startOf(i, start[i.name].trim());
    if (v) out[i.name] = v;
  }
  return out;
}
