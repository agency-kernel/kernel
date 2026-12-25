// Platform-neutral helpers of the native records blocks (table, tile, detail, form on the records API). The same
// rules as the web renderer's records blocks (web/src/records-blocks.tsx): a value is shown by its option or state
// label from the entity metadata, else by its format; labels come from the block, then the metadata, then the
// document strings. Nothing here names an entity, a field or a role: everything comes from the document and the API.
import { bothTimes, decimalScale, decimalText, fieldLabel, fieldOf, formatValue, getPath, interpolate, toneOf, type EntityMeta, type FormatOptions, type Row } from '@s4/runtime';

/** The options a document gives every format: its declared currency, a column's value -> tone map, a row's zone,
 *  and both times when its tenant shows them (bothTimes). */
export function formatOptions(doc: unknown, tones?: unknown, zone?: string): FormatOptions {
  const cur = (doc as any)?.settings?.currency;
  const o: FormatOptions = { ...bothTimes(doc) };
  if (zone) o.zone = zone;
  if (typeof cur === 'string') o.currency = cur;
  if (tones && typeof tones === 'object' && !Array.isArray(tones)) o.tones = tones as Record<string, string>;
  return o;
}

// A file value's text (ADR 031), shared with the web renderer.
import { fileText } from '@s4/runtime';

/** The display text of a field's value: option labels (several, in the order chosen), the state's label for the
 *  status field, a decimal in its own digits, else the value in its format. */
export function display(meta: EntityMeta | null, field: string, v: unknown, format: string | undefined, locale: string, o: FormatOptions = {}): string {
  const f = meta?.fields.find((x) => x.name === field);
  const optionLabel = (x: unknown) => f?.options.find((op) => op.value === x)?.label ?? formatValue(x, undefined, locale);
  if (f && f.options.length && Array.isArray(v)) return v.length ? v.map(optionLabel).join(', ') : '—';
  if (f && f.options.length) return optionLabel(v);
  if (meta?.status_field === field) return meta.states.find((s) => s.value === v)?.label ?? String(v ?? '—');
  // a decimal in its own digits, grouped in the locale (x-decimal-ui), unless a format is asked for
  if (f?.type === 'decimal' && !format) return decimalText(v, locale, decimalScale(f.rules)) ?? formatValue(v, format, locale, o);
  // a file (ADR 031): its name and size, never its digest (the bytes come through the web client for now)
  if (f?.type === 'file') return fileText(v, locale) ?? formatValue(null, format, locale, o);
  return formatValue(v, format, locale, o);
}

/** A column's or field's label: its own, else the metadata's, else the document strings. */
export function labelOf(strings: Record<string, string>, meta: EntityMeta | null, c: unknown): string {
  if (c && typeof c === 'object' && typeof (c as any).label === 'string' && (c as any).label) return (c as any).label;
  const name = fieldOf(c as any);
  return meta?.fields.find((f) => f.name === name)?.label ?? fieldLabel(strings, name);
}

/** The zone a block's `zone_field` names on a row, if any. */
export function zoneOf(p: { zone_field?: string }, row: Row | undefined): string | undefined {
  return p.zone_field && row?.[p.zone_field] ? String(row[p.zone_field]) : undefined;
}

/** A saved view's columns (JSON list of field names in page state) pick and order among the configured columns;
 *  unknown names are ignored, and a view that picks none keeps the configured ones. */
export function columnsFor<C>(columns: C[], viewCols: string | undefined): C[] {
  let wanted: unknown = null;
  try {
    wanted = viewCols ? JSON.parse(viewCols) : null;
  } catch {
    wanted = null;
  }
  if (!Array.isArray(wanted) || !wanted.length) return columns;
  const picked = wanted.map((w) => columns.find((c) => fieldOf(c as any) === w)).filter((c): c is C => c !== undefined);
  return picked.length ? picked : columns;
}

/** The list's range line: `{from}–{to} of {total}` for the page shown. */
export function rangeText(template: string, page: number, size: number, shown: number, total: number): string {
  return interpolate(template, { from: String(total ? page * size + 1 : 0), to: String(Math.min(total, page * size + shown)), total: String(total) });
}

/** The card a row becomes on a narrow list: the block's `card`, else the first column as title and the rest as meta. */
export function cardOf(p: { card?: { title: string; meta?: string[]; badge?: string; tones?: unknown } }, cols: unknown[]): { title: string; meta?: string[]; badge?: string; tones?: unknown } {
  return p.card ?? { title: fieldOf(cols[0] as any), meta: cols.slice(1).map((c) => fieldOf(c as any)) };
}

/** Whether a list draws as cards: asked for (`view`), or its own width is under the cards threshold. */
export function drawsCards(view: 'table' | 'cards', width: number | null, below: number): boolean {
  return view === 'cards' || (width !== null && width < below);
}

/** The next sort on a header press: ascending, then descending, then ascending again. */
export function nextSort(sort: string, field: string): string {
  return sort === field ? `-${field}` : field;
}
export function sortState(sort: string, field: string): 'ascending' | 'descending' | 'none' {
  return sort === field ? 'ascending' : sort === `-${field}` ? 'descending' : 'none';
}

/** A tile's accent tone: a threshold's tone when one holds, else the tile's own tone, else neutral. */
export function tileTone(threshold: 'warning' | 'danger' | 'neutral', tone: unknown): string {
  if (threshold !== 'neutral') return threshold;
  return tone === undefined ? 'neutral' : toneOf(tone);
}

/** Why a row's command is not offered now: the row's state, labelled from the metadata. */
export function unavailableText(s: (k: string, f?: string) => string, meta: EntityMeta | null | undefined, row: Row): string {
  const f = meta?.status_field;
  const st = f ? row[f] : undefined;
  if (st === undefined || st === null) return s('action.unavailable', 'Not available');
  return interpolate(s('action.unavailable_in', 'Not possible while {state}'), { state: meta!.states.find((x) => x.value === st)?.label ?? String(st) });
}

/** A reason code as text: the screen strings, else the pack's refusal texts in the metadata; `{field}` labelled. */
export function reasonText(s: (k: string, f?: string) => string, meta: EntityMeta | null, code: string, params: Record<string, string> = {}, fallback?: string): string {
  const label = (f?: string) => (f ? (meta?.fields.find((x) => x.name === f)?.label ?? f) : '');
  const text = s(`reason.${code}`, meta?.messages?.[`reason.${code}`] ?? fallback ?? code);
  return interpolate(text, { ...params, ...(params.field ? { field: label(params.field) } : {}) });
}

/** A row's value at a (dotted) path. */
export const valueAt = (row: Row, path: string) => getPath(row, path);

/** Offset of an IANA zone at an instant, in ms (wall clock minus UTC). */
export function zoneOffset(ms: number, zone: string): number {
  const p = Object.fromEntries(
    new Intl.DateTimeFormat('en-US', { timeZone: zone, hourCycle: 'h23', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
      .formatToParts(new Date(ms))
      .map((x) => [x.type, x.value]),
  );
  return Date.UTC(+p.year, +p.month - 1, +p.day, +p.hour, +p.minute) - (ms - (ms % 60000));
}

/** An instant as a wall time `YYYY-MM-DDTHH:mm` in `zone` (the record's own), else in the reader's zone. */
export function localInput(v: unknown, zone?: string): string {
  if (!v) return '';
  const ms = Date.parse(String(v));
  if (Number.isNaN(ms)) return '';
  if (zone) return new Date(ms + zoneOffset(ms, zone)).toISOString().slice(0, 16);
  const d = new Date(ms);
  const p2 = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p2(d.getMonth() + 1)}-${p2(d.getDate())}T${p2(d.getHours())}:${p2(d.getMinutes())}`;
}

/** The UTC instant (RFC 3339) of a wall time `YYYY-MM-DDTHH:mm` in `zone` (two passes absorb a DST change), else in
 *  the reader's zone; '' while the typed text is not a whole wall time yet. */
export function fromLocalInput(local: string, zone?: string): string {
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(local)) return '';
  if (!zone) {
    const ms = Date.parse(local);
    return Number.isNaN(ms) ? '' : new Date(ms).toISOString();
  }
  const guess = Date.parse(`${local}:00Z`);
  if (Number.isNaN(guess)) return '';
  const first = guess - zoneOffset(guess, zone);
  return new Date(guess - zoneOffset(first, zone)).toISOString();
}

/** The largest integer range drawn as a scale of choices (a 1–5 rating); a wider one is a number box. */
export const SCALE_MAX_STEPS = 11;
/** The integer scale of a bounded int field, or null when it is a number box. */
export function scaleOf(min: number | null | undefined, max: number | null | undefined): number[] | null {
  if (typeof min !== 'number' || typeof max !== 'number' || max < min || max - min >= SCALE_MAX_STEPS) return null;
  return Array.from({ length: max - min + 1 }, (_, i) => min + i);
}
/** The options chosen of a multiple field after one is toggled, in the options' order. */
export function toggled(options: string[], chosen: unknown, o: string, on: boolean): string[] {
  const now = Array.isArray(chosen) ? chosen.map(String) : [];
  return options.filter((x) => (x === o ? on : now.includes(x)));
}
/** A number box's text as the value sent: an emptied box is null, text that is not a whole number is kept as typed. */
export function intOf(text: string): number | null | string {
  if (text.trim() === '') return null;
  return /^-?\d+$/.test(text.trim()) ? Number(text.trim()) : text;
}

/** The name a downloaded file is written under in the app's cache (ADR 031): the file's own name, any path separator or
 *  control character made `_`, so the name can never leave the cache folder; `file` when nothing is left. */
export function cacheName(name: string): string {
  const safe = name.replace(/[\\/\u0000-\u001f]/g, '_').replace(/^\.+/, '_');
  return safe.trim() === '' ? 'file' : safe;
}
