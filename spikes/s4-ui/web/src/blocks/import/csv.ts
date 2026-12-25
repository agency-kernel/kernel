// Files for the import block (B5), in the browser: the CSV template (the export's header row: the fields' labels), a
// parser for what a spreadsheet saves (RFC 4180: quotes, doubled quotes, CRLF or LF, a BOM, `,` or `;`), and the
// mapping of a parsed file to items: headers by label or field name, closed-list cells by option label or value.
// Nothing is judged here beyond shape: the server refuses each row as the single create would.
import type { EntityMeta } from '@s4/runtime';
import type { Column, Sheet } from './sheet.ts';

/** One CSV cell as the export writes it: quoted when it holds a separator, a quote or a line break. A cell that a
 *  spreadsheet would run as a formula is prefixed with `'`. */
export function cell(v: string): string {
  const safe = /^[=+\-@\t\r]/.test(v) ? `'${v}` : v;
  return /[",;\r\n]/.test(safe) ? `"${safe.replace(/"/g, '""')}"` : safe;
}

/** The template: the header row of the fields' labels, as the export writes it. */
export function template(fields: string[], meta: EntityMeta): string {
  return `${fields.map((f) => cell(meta.fields.find((x) => x.name === f)?.label ?? f)).join(',')}\r\n`;
}

/** The Excel template's columns: a closed list offers its labels, a reference the names the reader may use. */
export function sheetColumns(fields: string[], meta: EntityMeta, refs: Record<string, RefLookup>): Column[] {
  return fields.map((f) => {
    const m = meta.fields.find((x) => x.name === f);
    const at = refs[f];
    const names = at && !('refused' in at) ? (at.names ?? []) : [];
    const options = m?.options?.length ? m.options.map((o) => o.label) : m?.type === 'bool' ? ['true', 'false'] : names;
    return { label: m?.label ?? f, options, date: m?.type === 'date', several: m?.type === 'json' };
  });
}

/** Parses CSV text into rows of cells, blank lines left out. */
export const parse = (text: string): string[][] => parseCsv(text).rows;

/** Parses CSV text into rows of cells, each with its number in the file. The separator is the header line's first `,` or `;` outside quotes. */
export function parseCsv(text: string): Sheet {
  const s = text.replace(/^﻿/, '');
  let sep = ',';
  for (let i = 0, q = false; i < s.length && s[i] !== '\n'; i++) {
    if (s[i] === '"') q = !q;
    else if (!q && (s[i] === ',' || s[i] === ';')) {
      sep = s[i];
      break;
    }
  }
  const rows: string[][] = [];
  let row: string[] = [];
  let cur = '';
  let q = false;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (q) {
      if (c === '"' && s[i + 1] === '"') (cur += '"'), i++;
      else if (c === '"') q = false;
      else cur += c;
    } else if (c === '"' && cur === '') q = true;
    else if (c === sep) row.push(cur), (cur = '');
    else if (c === '\n' || c === '\r') {
      if (c === '\r' && s[i + 1] === '\n') i++;
      row.push(cur), rows.push(row), (row = []), (cur = '');
    } else cur += c;
  }
  if (cur !== '' || row.length) row.push(cur), rows.push(row);
  const kept = rows.flatMap((r, i) => (r.some((x) => x.trim() !== '') ? [{ r, at: i + 1 }] : []));
  return { rows: kept.map((k) => k.r), at: kept.map((k) => k.at) };
}

export type Problem = { row: number; code: string; params: Record<string, string> };
export type Mapped = { columns: (string | null)[]; items: { row: number; fields: Record<string, unknown> }[]; problems: Problem[] };

const norm = (s: string) => s.trim().toLowerCase();

/** The records a reference cell may name (G-PCA-4): each normalised label or code to the values (ids) it names. */
export type RefIndex = Map<string, string[]> & { names?: string[] };
/** A reference column that cannot be looked up (its list is too long, or its query refused): reported once, and
 *  every row filling that column is left out, so a name is never resolved from a partial list. */
export type RefRefused = { refused: { code: string; params: Record<string, string> } };
export type RefLookup = RefIndex | RefRefused;

/** One page of a reference's query, as `RecordsApi.query` answers it. */
export type RefPage = { rows: Record<string, unknown>[]; error?: { code: string; params?: Record<string, string> }; total?: number; more?: boolean };

/** Reads every row of a reference's query, page by page (`page(offset)`), up to `max` (G-PCA-4). The server may clamp
 *  a page below what is asked, so the next offset is the rows read so far and the end is the reported total (or `more`
 *  false, or an empty page). Past `max`, or on the query's own error, the column is refused rather than read in part. */
export async function readRefRows(page: (offset: number) => Promise<RefPage>, max: number, field: string): Promise<Record<string, unknown>[] | RefRefused> {
  const rows: Record<string, unknown>[] = [];
  const tooLong: RefRefused = { refused: { code: 'import.ref_list_too_long', params: { row: '1', field, max: String(max) } } };
  for (;;) {
    const r = await page(rows.length);
    if (r.error) return { refused: { code: r.error.code, params: { ...(r.error.params ?? {}), row: '1', field } } };
    if ((r.total ?? 0) > max) return tooLong;
    rows.push(...r.rows);
    if (rows.length > max) return tooLong;
    const done = !r.rows.length || (r.total !== undefined ? rows.length >= r.total : r.more !== true);
    if (done) return rows;
  }
}

/** Indexes the rows of a reference's query by value, label and code; a key naming two records keeps both (ambiguous). */
export function refIndex(rows: Record<string, unknown>[], spec: { value?: string; label?: string; code?: string }): RefIndex {
  const idx: RefIndex = new Map();
  const add = (k: unknown, v: string) => {
    if (typeof k !== 'string' && typeof k !== 'number') return;
    const key = norm(String(k));
    if (!key) return;
    const at = idx.get(key) ?? [];
    if (!at.includes(v)) idx.set(key, [...at, v]);
  };
  for (const r of rows) {
    const v = r[spec.value ?? 'id'];
    if (typeof v !== 'string' || !v) continue;
    add(v, v);
    add(r[spec.label ?? 'name'], v);
    if (spec.code) add(r[spec.code], v);
  }
  // what a template offers: each name that means one record
  idx.names = [...new Set(rows.map((r) => r[spec.label ?? 'name']).filter((x): x is string => typeof x === 'string' && idx.get(norm(x))?.length === 1))];
  return idx;
}

/** Maps parsed rows to create items. Row numbers are the file's (the header is row 1). Unknown headers are reported
 *  and ignored; a closed-list cell takes the option whose label or value it names; a reference cell in `refs` the one
 *  record it names by label or code (none or two: reported, the row not sent); ints become numbers; an empty
 *  cell is left out. A file over `max` rows is refused whole (nothing sent). The `fixed` values (e.g. the page's site
 *  and the kind of person) go with every row and win: a column naming one of them is not read (reported as unknown),
 *  so a file can never move its rows elsewhere. */
export function mapRows(rows: string[][], fieldsIn: string[], meta: EntityMeta, fixedIn: Record<string, string | string[]>, max: number, refs: Record<string, RefLookup> = {}, at?: number[]): Mapped {
  const problems: Problem[] = [];
  const fixed = Object.fromEntries(Object.entries(fixedIn).filter(([, v]) => v !== ''));
  const fields = fieldsIn.filter((f) => !(f in fixed));
  if (!rows.length) return { columns: [], items: [], problems: [{ row: 1, code: 'import.empty', params: {} }] };
  const columns = rows[0].map((h) => {
    const f = fields.find((x) => norm(x) === norm(h) || norm(meta.fields.find((m) => m.name === x)?.label ?? '\u0000') === norm(h));
    if (!f && h.trim() !== '') problems.push({ row: 1, code: 'import.unknown_column', params: { column: h.trim() } });
    return f ?? null;
  });
  // a reference column that cannot be looked up is reported once (at the header row) when the file fills it
  for (const f of new Set(columns)) {
    const at = f ? refs[f] : undefined;
    if (at && 'refused' in at && rows.slice(1).some((r) => columns.some((c, j) => c === f && (r[j] ?? '').trim() !== '')))
      problems.push({ row: 1, code: at.refused.code, params: at.refused.params });
  }
  const body = rows.slice(1);
  // the header is the file's first row that holds anything; blank rows move no number
  const rowAt = (i: number) => at?.[i + 1] ?? i + 2;
  if (body.length > max) return { columns, items: [], problems: [...problems, { row: 1, code: 'import.too_many_rows', params: { max: String(max), count: String(body.length) } }] };
  const items = body.flatMap((r, i) => {
    const out: Record<string, unknown> = {};
    let named = true;
    columns.forEach((f, j) => {
      const raw = (r[j] ?? '').trim();
      if (!f || raw === '') return;
      // a reference cell names one record the reader may read, by label or code (G-PCA-4); else its row is not sent
      if (f in refs) {
        const at = refs[f];
        if ('refused' in at) return void (named = false);
        // a field of several records takes several names, split as a multi-select's are below
        const several = meta.fields.find((x) => x.name === f)?.type === 'json';
        const parts = several && !at.has(norm(raw)) ? raw.split(/[;|]/).flatMap((p) => (at.has(norm(p)) ? [p] : p.split(','))) : [raw];
        const found: string[] = [];
        for (const part of parts.map((x) => x.trim()).filter(Boolean)) {
          const ids = at.get(norm(part)) ?? [];
          if (ids.length !== 1) {
            named = false;
            problems.push({ row: rowAt(i), code: ids.length ? 'import.ref_ambiguous' : 'import.ref_unknown', params: { row: String(rowAt(i)), field: f, value: part } });
            return;
          }
          if (!found.includes(ids[0])) found.push(ids[0]);
        }
        if (found.length) out[f] = several ? found : found[0];
        return;
      }
      const m = meta.fields.find((x) => x.name === f);
      // a multi-select cell (a json list of options, G-PCA-14) names several choices, split on ";" or "|", and on ","
      // only where the piece names no option whole (a label may hold a comma); each one an option's label or value,
      // else its row is not sent. A cell of separators alone names nothing and leaves the field out, as an empty cell.
      if (m?.type === 'json' && m.options?.length) {
        const options = m.options;
        const find = (part: string) => options.find((x) => norm(x.label) === norm(part) || norm(x.value) === norm(part));
        const parts = raw.split(/[;|]/).flatMap((p) => (find(p.trim()) ? [p] : p.split(',')));
        const picked: string[] = [];
        for (const part of parts.map((x) => x.trim()).filter(Boolean)) {
          const o = find(part);
          if (!o) {
            named = false;
            problems.push({ row: rowAt(i), code: 'import.value_not_option', params: { row: String(rowAt(i)), field: f, value: part } });
            return;
          }
          if (!picked.includes(String(o.value))) picked.push(String(o.value));
        }
        if (picked.length) out[f] = picked;
        return;
      }
      const opt = m?.options?.find((o) => norm(o.label) === norm(raw) || norm(o.value) === norm(raw));
      out[f] = opt ? opt.value : m?.type === 'int' && /^-?\d+$/.test(raw) ? Number(raw) : m?.type === 'bool' && /^(true|false)$/i.test(raw) ? raw.toLowerCase() === 'true' : raw;
    });
    return named ? [{ row: rowAt(i), fields: { ...fixed, ...out, ...fixed } }] : [];
  });
  return { columns, items, problems };
}
