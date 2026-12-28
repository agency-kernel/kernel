// Platform-neutral helpers shared by the compiler and both renderers (no React here).
import { evaluate } from '@marcbachmann/cel-js';
import { SIZE_CLASSES, SIZE_CLASS_MIN, type SizeClass } from '@s4/schema';

export function sizeClassFor(width: number): SizeClass {
  let found: SizeClass = 'compact';
  for (const sc of SIZE_CLASSES) if (width >= SIZE_CLASS_MIN[sc]) found = sc;
  return found;
}

/** Mobile-first cascade: the value at the nearest smaller-or-equal class applies. */
export function cascade<T>(v: T | Partial<Record<SizeClass, T>> | undefined, sc: SizeClass): T | undefined {
  if (v === undefined || v === null) return undefined;
  if (typeof v !== 'object' || Array.isArray(v)) return v as T;
  const rec = v as Partial<Record<SizeClass, T>>;
  if (!SIZE_CLASSES.some((k) => k in rec)) return v as T;
  let out: T | undefined;
  for (const k of SIZE_CLASSES) {
    if (k in rec) out = rec[k];
    if (k === sc) break;
  }
  return out;
}

export function getPath(obj: unknown, path: string): any {
  let cur: any = obj;
  for (const part of path.split('.')) {
    if (cur === null || cur === undefined) return undefined;
    cur = cur[part];
  }
  return cur;
}

// ---- CEL (ADR 015). Presentation rules only; a missing key is "false", never an error on screen.
const ROOTS = ['principal', 'client', 'form', 'row', 'item', 'view', 'selection', 'params', 'value', 'now'] as const;
export const COMPILE_TIME_ROOTS = new Set(['principal', 'client']);

export function celRoots(expr: string): Set<string> {
  const out = new Set<string>();
  // strip string literals first, then look for bare identifiers that start a path
  const code = expr.replace(/"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'/g, '""');
  for (const m of code.matchAll(/(?<![.\w])([a-z_][a-z0-9_]*)(?=\s*[.(]|\b)/gi)) {
    if ((ROOTS as readonly string[]).includes(m[1])) out.add(m[1]);
  }
  return out;
}

export function celEval(expr: string, ctx: Record<string, unknown>): unknown {
  return evaluate(expr, normalise(ctx) as any);
}

export function celBool(expr: string, ctx: Record<string, unknown>): boolean {
  try {
    return celEval(expr, ctx) === true;
  } catch {
    return false;
  }
}

export function celCheck(expr: string): string | null {
  try {
    // evaluate against an empty context: parse errors throw ParseError, missing keys throw EvaluationError
    evaluate(expr, {});
    return null;
  } catch (e: any) {
    return e?.name === 'ParseError' ? String(e.message).split('\n')[0] : null;
  }
}

function normalise(v: unknown): unknown {
  if (v === undefined) return null;
  if (Array.isArray(v)) return v.map(normalise);
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).filter(([, x]) => x !== undefined).map(([k, x]) => [k, normalise(x)]));
  return v;
}

/** Argument bindings: a bare path (`row.id`, `params.id`), a quoted literal, or a CEL expression. */
export function evalArgs(args: Record<string, string> | undefined, scope: Record<string, unknown>): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [k, expr] of Object.entries(args ?? {})) {
    if (/^"[^"]*"$|^'[^']*'$/.test(expr)) out[k] = expr.slice(1, -1);
    else if (/^[a-z_][\w.]*$/i.test(expr)) out[k] = String(getPath(scope, expr) ?? '');
    else {
      try {
        out[k] = String(celEval(expr, scope));
      } catch {
        out[k] = '';
      }
    }
  }
  return out;
}

// ---- formatting (deterministic: UTC, locale from the document)
import { formatValue, type FormatOptions } from './registry/formats.ts';
export { blankValue, bothTimes, formatValue, withTimes } from './registry/formats.ts';

export function fieldOf(c: string | { field: string }): string {
  return typeof c === 'string' ? c : c.field;
}

/** The value a table column shows for a row: its field's value; a `range`, `date_range` or `datetime_span` column
 *  (G-PCB-3, G-PCC-PW4, G-PCB-20) the pair of its field and `range.to` with its unit (`{ from, to, unit }`), null when
 *  both ends are empty. */
/** Formats a column draws over two fields: its own and `range.to`. */
const PAIR_FORMATS = new Set(['range', 'date_range', 'datetime_span']);
// G-UIK-3: a counter's total is its pair's high end (`range.to`)
PAIR_FORMATS.add('counter');

export function columnValue(row: unknown, col: unknown): unknown {
  if (typeof col === 'string') return getPath(row, col);
  const c = col as { field: string; format?: string; range?: { to?: string; unit?: unknown } };
  const from = getPath(row, c.field);
  if (!PAIR_FORMATS.has(c.format ?? '') || typeof c.range?.to !== 'string') return from;
  const to = getPath(row, c.range.to);
  const empty = (x: unknown) => x === null || x === undefined || x === '';
  if (empty(from) && empty(to)) return null;
  return { from, to, ...(typeof c.range.unit === 'string' ? { unit: c.range.unit } : {}) };
}

/** Whether a cell's value holds a run of at least 25 characters with no space (a URL, a long code; G-PCC-PW7): only
 *  such a cell may break inside a word, so it cannot widen its table past the frame, while short words stay whole. */
export function breaksAnywhere(v: unknown): boolean {
  return typeof v === 'string' && /\S{25,}/.test(v);
}

/** The column of a list that shows `field` (a list card's title, meta or badge field), else the field itself. */
export function columnFor(field: string, columns: readonly unknown[] | undefined): unknown {
  return (columns ?? []).find((c) => (typeof c === 'string' ? c : (c as { field?: unknown } | null)?.field) === field) ?? field;
}

/** Field label from the document strings (`field.<name>`), falling back to the last path segment. */
export function fieldLabel(strings: Record<string, string>, field: string, explicit?: string): string {
  if (explicit) return explicit;
  return strings[`field.${field}`] ?? field.split('.').pop()!.replace(/_/g, ' ');
}

export function interpolate(text: string, params: Record<string, string>): string {
  return text.replace(/\{(\w+)\}/g, (_, k) => params[k] ?? `{${k}}`);
}

/** A tile's caption (G-PCW-11): the figures it quotes in their places, a dash for one with nothing to tell; none of it
 *  before they are read. */
export function captionText(p: { caption?: string; caption_values?: string[]; format?: string }, row: Record<string, unknown> | undefined, locale: string, options: FormatOptions = {}): string | null {
  if (!p.caption) return null;
  if (!p.caption_values) return p.caption;
  if (!row) return null;
  return interpolate(p.caption, Object.fromEntries(p.caption_values.map((k) => [k, formatValue(row[k], k === 'part' || k === 'whole' ? 'number' : (p.format ?? 'number'), locale, options)])));
}

/** G-PCL-7: whether the locale's plural rule reads `n` as one (English 1; French 0 and 1). */
export function pluralOne(locale: string, n: number): boolean {
  try {
    return new Intl.PluralRules(locale).select(n) === 'one';
  } catch {
    return n === 1;
  }
}

/** G-PCL-7: the template of a count: `one` (a `<key>.one` string) where the locale reads `n` as one and the language
 *  has that string, else `many`. */
export function pluralTemplate(locale: string, n: number, many: string, one: string | undefined): string {
  return one && pluralOne(locale, n) ? one : many;
}

/** A layer of strings over another (a tenant's over the core's): its own text wins, and a count text it sets without
 *  its singular (`<key>` but no `<key>.one`) drops the singular underneath, so "1 ligne(s) lue(s)." stays the layer's
 *  instead of turning into the core's "1 ligne lue.". */
export function overlayStrings(base: Readonly<Record<string, string>>, over: Readonly<Record<string, string>>): Record<string, string> {
  const out: Record<string, string> = { ...base, ...over };
  for (const k of Object.keys(over)) if (!k.endsWith('.one') && !(`${k}.one` in over)) delete out[`${k}.one`];
  return out;
}

/** G-PCL-7: a count's text from the strings: `<key>.one` where the locale reads `n` as one ("1 actif"), else `<key>`
 *  (or `fallback`); `{n}` is the count unless `params` gives it (a capped "9+"). */
export function countText(ctx: { s(key: string, fallback?: string): string; locale: string }, key: string, n: number, fallback?: string, params: Record<string, string> = {}): string {
  return interpolate(pluralTemplate(ctx.locale, n, ctx.s(key, fallback), ctx.s(`${key}.one`, '')), { n: String(n), ...params });
}

/** The calendar day of an instant (`YYYY-MM-DD`) in `zone`; the reader's own zone when it is missing or unknown. */
export function localDay(at: Date, zone?: string): string {
  const day = (timeZone?: string) => new Intl.DateTimeFormat('en-CA', { timeZone, year: 'numeric', month: '2-digit', day: '2-digit' }).format(at);
  try {
    return day(zone);
  } catch {
    return day();
  }
}
