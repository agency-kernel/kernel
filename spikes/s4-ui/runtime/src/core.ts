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

/**
 * A value as text. An instant (`datetime`, `datetime-short`, `time`, and `date` of an instant) shows as a wall time
 * in `zone` (the record's own, e.g. a session's `time_zone`), else in the reader's zone; never in UTC. A calendar date
 * (`YYYY-MM-DD`) is that date, whatever the zone.
 */
export function formatValue(v: unknown, format: string | undefined, locale: string, zone?: string): string {
  if (v === null || v === undefined || v === '') return '—';
  const timeZone = knownZone(zone);
  const at = (opts: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(locale, { ...opts, timeZone }).format(new Date(String(v)));
  switch (format) {
    case 'datetime':
      return at({ weekday: 'short', day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' });
    case 'datetime-short':
      return at({ weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
    case 'time':
      return at({ hour: '2-digit', minute: '2-digit' });
    case 'date':
      // a calendar date names no instant: shown as that date
      if (/^\d{4}-\d{2}-\d{2}$/.test(String(v))) return new Intl.DateTimeFormat(locale, { weekday: 'short', day: 'numeric', month: 'short', timeZone: 'UTC' }).format(new Date(String(v)));
      return at({ weekday: 'short', day: 'numeric', month: 'short' });
    case 'hours':
      return `${new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(Number(v))} h`;
    case 'currency':
      return new Intl.NumberFormat(locale, { style: 'currency', currency: 'EUR' }).format(Number(v));
    case 'percent':
      return new Intl.NumberFormat(locale, { style: 'percent' }).format(Number(v));
    case 'integer':
      return new Intl.NumberFormat(locale, { maximumFractionDigits: 0 }).format(Number(v));
    default:
      if (Array.isArray(v)) return v.join(', ');
      if (typeof v === 'boolean') return v ? '✓' : '✗';
      return String(v);
  }
}

export function fieldOf(c: string | { field: string }): string {
  return typeof c === 'string' ? c : c.field;
}

/** Field label from the document strings (`field.<name>`), falling back to the last path segment. */
export function fieldLabel(strings: Record<string, string>, field: string, explicit?: string): string {
  if (explicit) return explicit;
  return strings[`field.${field}`] ?? field.split('.').pop()!.replace(/_/g, ' ');
}

export function interpolate(text: string, params: Record<string, string>): string {
  return text.replace(/\{(\w+)\}/g, (_, k) => params[k] ?? `{${k}}`);
}
