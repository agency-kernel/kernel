// What a form posting to a declared module route shows and sends (`route-form@1`, `@2`). Pure: the block renders it.
import type { CallInput, DocCall } from '@s4/schema';
import { evalArgs } from './core.ts';

type Values = Record<string, string>;

/** The inputs shown now: those the page lays out (all when it names none), each only while its `only_if` holds. */
export function shownInputs(decl: DocCall, layout: string[] | undefined, values: Values): CallInput[] {
  const pick = layout ? layout.map((n) => decl.input.find((i) => i.name === n)).filter((i): i is CallInput => !!i) : decl.input;
  return pick.filter((i) => !i.only_if || Object.entries(i.only_if).every(([k, vs]) => vs.includes(values[k] ?? '')));
}

/** The request body: every shown input with a value, typed as the route reads it (an int as a number, a time with
 * seconds, a list as an array). An emptied input is left out: the route keeps what is stored. */
export function bodyOf(inputs: CallInput[], values: Values): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const i of inputs) {
    const v = (values[i.name] ?? '').trim();
    if (v === '') continue;
    out[i.name] = i.type === 'int' ? Number(v) : i.type === 'time' && /^\d{2}:\d{2}$/.test(v) ? `${v}:00` : i.type === 'datetime' ? instant(v) : i.type === 'list' ? v.split(',').map((x) => x.trim()).filter(Boolean) : v;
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

/** A form with fixed inputs (`values` of route-form@2, G56): what it shows and what it sends. A fixed input is never
 * shown (the form cannot change it) and is sent with every preview and write when it has a value; `only_if` reads it
 * like any value, so a kind fixed by the page shows that kind's inputs only. */
export function fixedForm(decl: DocCall, layout: string[] | undefined, values: Values, fixed: Values): { shown: CallInput[]; body: Record<string, unknown>; ready: boolean } {
  const all = { ...values, ...fixed };
  const isFixed = (n: string) => Object.hasOwn(fixed, n);
  const shown = shownInputs(decl, layout, all).filter((i) => !isFixed(i.name));
  const sent = decl.input.filter((i) => isFixed(i.name));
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
