// CSV for the import block (B5), in the browser: the template (the export's header row: the fields' labels), a
// parser for what a spreadsheet saves (RFC 4180: quotes, doubled quotes, CRLF or LF, a BOM, `,` or `;`), and the
// mapping of a parsed file to items: headers by label or field name, closed-list cells by option label or value.
// Nothing is judged here beyond shape: the server refuses each row as the single create would.
import type { EntityMeta } from '@s4/runtime';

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

/** Parses CSV text into rows of cells. The separator is the header line's first `,` or `;` outside quotes. */
export function parse(text: string): string[][] {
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
  return rows.filter((r) => r.some((x) => x.trim() !== ''));
}

export type Problem = { row: number; code: string; params: Record<string, string> };
export type Mapped = { columns: (string | null)[]; items: { row: number; fields: Record<string, unknown> }[]; problems: Problem[] };

const norm = (s: string) => s.trim().toLowerCase();

/** Maps parsed rows to create items. Row numbers are the file's (the header is row 1). Unknown headers are reported
 *  and ignored; a closed-list cell takes the option whose label or value it names; ints become numbers; an empty
 *  cell is left out. A file over `max` rows is refused whole (nothing sent). The `fixed` values (e.g. the page's site
 *  and the kind of person) go with every row and win: a column naming one of them is not read (reported as unknown),
 *  so a file can never move its rows elsewhere. */
export function mapRows(rows: string[][], fieldsIn: string[], meta: EntityMeta, fixedIn: Record<string, string>, max: number): Mapped {
  const problems: Problem[] = [];
  const fixed = Object.fromEntries(Object.entries(fixedIn).filter(([, v]) => v !== ''));
  const fields = fieldsIn.filter((f) => !(f in fixed));
  if (!rows.length) return { columns: [], items: [], problems: [{ row: 1, code: 'import.empty', params: {} }] };
  const columns = rows[0].map((h) => {
    const f = fields.find((x) => norm(x) === norm(h) || norm(meta.fields.find((m) => m.name === x)?.label ?? '\u0000') === norm(h));
    if (!f && h.trim() !== '') problems.push({ row: 1, code: 'import.unknown_column', params: { column: h.trim() } });
    return f ?? null;
  });
  const body = rows.slice(1);
  if (body.length > max) return { columns, items: [], problems: [...problems, { row: 1, code: 'import.too_many_rows', params: { max: String(max), count: String(body.length) } }] };
  const items = body.map((r, i) => {
    const out: Record<string, unknown> = {};
    columns.forEach((f, j) => {
      const raw = (r[j] ?? '').trim();
      if (!f || raw === '') return;
      const m = meta.fields.find((x) => x.name === f);
      const opt = m?.options?.find((o) => norm(o.label) === norm(raw) || norm(o.value) === norm(raw));
      out[f] = opt ? opt.value : m?.type === 'int' && /^-?\d+$/.test(raw) ? Number(raw) : m?.type === 'bool' && /^(true|false)$/i.test(raw) ? raw.toLowerCase() === 'true' : raw;
    });
    return { row: i + 2, fields: { ...fixed, ...out, ...fixed } };
  });
  return { columns, items, problems };
}
