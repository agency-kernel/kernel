// Excel files (.xlsx) for the import block, in the browser and without a library: the first sheet of a file as rows of
// text, and the template, whose closed lists are drop-downs. A workbook is a zip of XML files (ECMA-376); this reads
// the parts an import needs (cells, shared strings, which formats are dates) and nothing else: no formula is run, no
// link is followed. What a file may unpack to is capped, the empty cells before a far column included, so a small file
// cannot fill the page's memory.

/** Rows as read, with the number each has in the file (blank rows are left out, numbers are not moved). */
export type Sheet = { rows: string[][]; at: number[] };

/** Most bytes a chosen file may have, and most a workbook's parts may unpack to. */
export const MAX_FILE = 5 * 1024 * 1024;
const MAX_UNPACKED = 50 * 1024 * 1024;
/** Excel's own number of columns: a cell reference beyond it is not one. */
const MAX_COLUMNS = 16384;
/** The bytes an empty cell takes in the page. */
const EMPTY_CELL = 8;

export class SheetError extends Error {
  code: string;
  constructor(code: string) {
    super(code);
    this.code = code;
  }
}
const unreadable = () => new SheetError('import.unreadable');

export const isXlsx = (b: Uint8Array) => b[0] === 0x50 && b[1] === 0x4b && b[2] === 3 && b[3] === 4;

type Entry = { method: number; packed: Uint8Array };

/** The files of a zip, by name, from its central directory. */
function entries(b: Uint8Array): Map<string, Entry> {
  const v = new DataView(b.buffer, b.byteOffset, b.byteLength);
  let end = b.length - 22;
  while (end >= 0 && v.getUint32(end, true) !== 0x06054b50) end--;
  if (end < 0) throw unreadable();
  const out = new Map<string, Entry>();
  let p = v.getUint32(end + 16, true);
  for (let i = v.getUint16(end + 10, true); i > 0; i--) {
    if (v.getUint32(p, true) !== 0x02014b50) throw unreadable();
    const [size, name, extra, note, local] = [v.getUint32(p + 20, true), v.getUint16(p + 28, true), v.getUint16(p + 30, true), v.getUint16(p + 32, true), v.getUint32(p + 42, true)];
    const start = local + 30 + v.getUint16(local + 26, true) + v.getUint16(local + 28, true);
    if (start + size > b.length) throw unreadable();
    out.set(new TextDecoder().decode(b.subarray(p + 46, p + 46 + name)), { method: v.getUint16(p + 10, true), packed: b.subarray(start, start + size) });
    p += 46 + name + extra + note;
  }
  return out;
}

/** One part as text; `left` is what may still be unpacked from this file. */
async function text(e: Entry | undefined, left: { n: number }): Promise<string> {
  if (!e) return '';
  if (e.method !== 0 && e.method !== 8) throw unreadable();
  const packed = new Blob([e.packed as BlobPart]).stream();
  const r = (e.method === 8 ? packed.pipeThrough(new DecompressionStream('deflate-raw')) : packed).getReader();
  const d = new TextDecoder();
  let out = '';
  for (;;) {
    const { done, value } = await r.read();
    if (done) return out + d.decode();
    left.n -= value.length;
    if (left.n < 0) {
      await r.cancel().catch(() => {});
      throw new SheetError('import.too_large');
    }
    out += d.decode(value, { stream: true });
  }
}

const NAMED: Record<string, string> = { lt: '<', gt: '>', amp: '&', quot: '"', apos: "'" };
const plain = (s: string) =>
  s.replace(/&(#x[0-9a-f]+|#\d+|\w+);/gi, (all, n: string) => {
    if (n[0] !== '#') return NAMED[n] ?? all;
    const c = n[1].toLowerCase() === 'x' ? parseInt(n.slice(2), 16) : Number(n.slice(1));
    return c <= 0x10ffff ? String.fromCodePoint(c) : all;
  });
const attr = (tag: string, name: string) => plain(new RegExp(`(?:^|\\s)${name}="([^"]*)"`).exec(tag)?.[1] ?? '');
/** The text of a string item: its runs joined, without the reading aid some languages add. */
const runs = (xml: string) => [...xml.replace(/<rPh\b[\s\S]*?<\/rPh>/g, '').matchAll(/<t(?:\s[^>]*)?>([^<]*)<\/t>/g)].map((m) => plain(m[1])).join('');

/** Which cell formats show a date: Excel stores a date as a number, and only its format tells. */
function dateFormats(styles: string): boolean[] {
  const own = new Map([...styles.matchAll(/<numFmt\b([^>]*)>/g)].map((m) => [attr(m[1], 'numFmtId'), attr(m[1], 'formatCode')]));
  const cells = /<cellXfs\b[^>]*>([\s\S]*?)<\/cellXfs>/.exec(styles)?.[1] ?? '';
  return [...cells.matchAll(/<xf\b([^>]*)>/g)].map((m) => {
    const id = attr(m[1], 'numFmtId');
    const code = own.get(id);
    return code !== undefined ? /[dy]/i.test(code.replace(/"[^"]*"|\[[^\]]*\]|\\./g, '')) : ['14', '15', '16', '17', '22'].includes(id);
  });
}

/** A date's number as `YYYY-MM-DD`: days since 30 December 1899, or since 1904 in a file that says so. */
function day(n: number, from1904: boolean): string {
  const d = new Date(Date.UTC(from1904 ? 1904 : 1899, from1904 ? 0 : 11, from1904 ? 1 : 30) + Math.floor(n) * 86_400_000);
  return Number.isNaN(d.getTime()) ? String(n) : d.toISOString().slice(0, 10);
}

const column = (ref: string) => [...(/^[A-Z]+/.exec(ref)?.[0] ?? '')].reduce((n, c) => n * 26 + c.charCodeAt(0) - 64, 0) - 1;

/** The rows of a workbook's first sheet. */
export async function readXlsx(b: Uint8Array): Promise<Sheet> {
  try {
    const zip = entries(b);
    const left = { n: MAX_UNPACKED };
    const part = (name: string) => text(zip.get(name), left);
    const book = await part('xl/workbook.xml');
    const rels = await part('xl/_rels/workbook.xml.rels');
    const id = attr(/<sheet\b([^>]*)>/.exec(book)?.[1] ?? '', 'r:id');
    const target = [...rels.matchAll(/<Relationship\b([^>]*)>/g)].map((m) => m[1]).find((r) => attr(r, 'Id') === id);
    const path = target ? attr(target, 'Target') : 'worksheets/sheet1.xml';
    const sheet = await part(path.startsWith('/') ? path.slice(1) : `xl/${path}`);
    if (!sheet) throw unreadable();
    const shared = [...(await part('xl/sharedStrings.xml')).matchAll(/<si>([\s\S]*?)<\/si>|<si\/>/g)].map((m) => runs(m[1] ?? ''));
    const dates = dateFormats(await part('xl/styles.xml'));
    const from1904 = /<workbookPr\b[^>]*\bdate1904="(1|true)"/.test(book);
    const out: Sheet = { rows: [], at: [] };
    let number = 0;
    for (const r of sheet.matchAll(/<row\b([^>]*?)(?:\/>|>([\s\S]*?)<\/row>)/g)) {
      number = Number(attr(r[1], 'r')) || number + 1;
      const row: string[] = [];
      for (const c of (r[2] ?? '').matchAll(/<c\b([^>]*?)(?:\/>|>([\s\S]*?)<\/c>)/g)) {
        const ref = attr(c[1], 'r');
        const i = ref ? column(ref) : row.length;
        if (i < 0 || i >= MAX_COLUMNS) throw unreadable();
        const kind = attr(c[1], 't');
        const body = c[2] ?? '';
        const v = plain(/<v(?:\s[^>]*)?>([^<]*)<\/v>/.exec(body)?.[1] ?? '');
        // the empty cells a far column stands for take memory without a byte in the file: they count too
        left.n -= EMPTY_CELL * Math.max(0, i - row.length);
        if (left.n < 0) throw new SheetError('import.too_large');
        while (row.length < i) row.push('');
        if (kind === 's') row[i] = shared[Number(v)] ?? '';
        else if (kind === 'inlineStr') row[i] = runs(body);
        else if (kind === 'b') row[i] = v === '1' ? 'true' : 'false';
        else if (kind === 'e') row[i] = '';
        else row[i] = !kind || kind === 'n' ? (v !== '' && dates[Number(attr(c[1], 's') || 0)] ? day(Number(v), from1904) : v) : v;
      }
      if (row.some((x) => x.trim() !== '')) out.rows.push(row), out.at.push(number);
    }
    return out;
  } catch (e) {
    throw e instanceof SheetError ? e : unreadable();
  }
}

/** A column of the template: its label, the values it offers, whether it holds dates or several values. */
export type Column = { label: string; options: string[]; date?: boolean; several?: boolean };

const esc = (s: string) => s.replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f]/g, '').replace(/[<>&"]/g, (c) => ({ '<': '&lt;', '>': '&gt;', '&': '&amp;', '"': '&quot;' })[c]!);
const letters = (i: number): string => (i >= 26 ? letters(Math.floor(i / 26) - 1) : '') + String.fromCharCode(65 + (i % 26));
const cellText = (i: number, row: number, v: string, style = 0) => `<c r="${letters(i)}${row}" t="inlineStr" s="${style}"><is><t xml:space="preserve">${esc(v)}</t></is></c>`;

/** The Excel template: the labels, a drop-down under each closed list for `rows` rows, dates shown as `YYYY-MM-DD`.
 *  The lists are on a second, hidden sheet. A column of several values offers one at a time and takes any text. `filled` rows follow the labels. */
export function writeTemplate(columns: Column[], rows: number, filled: string[][] = []): Uint8Array {
  const ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"';
  const rel = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
  const type = 'application/vnd.openxmlformats-officedocument.spreadsheetml';
  const head = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n';
  const last = rows + 1;
  const lists = columns.flatMap((c, i) => (c.options.length ? [{ ...c, i }] : []));
  const checks = lists.map((c) => `<dataValidation type="list" allowBlank="1" showErrorMessage="${c.several ? 0 : 1}" sqref="${letters(c.i)}2:${letters(c.i)}${last}"><formula1>Lists!$${letters(c.i)}$1:$${letters(c.i)}$${c.options.length}</formula1></dataValidation>`);
  const longest = Math.max(0, ...lists.map((c) => c.options.length));
  const listRows = Array.from({ length: longest }, (_, r) => `<row r="${r + 1}">${lists.flatMap((c) => (r < c.options.length ? [cellText(c.i, r + 1, c.options[r])] : [])).join('')}</row>`);
  const files: [string, string][] = [
    ['[Content_Types].xml', `<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="${type}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="${type}.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="${type}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="${type}.styles+xml"/></Types>`],
    ['_rels/.rels', `<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="${rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>`],
    ['xl/workbook.xml', `<workbook ${ns} xmlns:r="${rel}"><sheets><sheet name="Import" sheetId="1" r:id="rId1"/><sheet name="Lists" sheetId="2" state="hidden" r:id="rId2"/></sheets></workbook>`],
    ['xl/_rels/workbook.xml.rels', `<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="${rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="${rel}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="${rel}/styles" Target="styles.xml"/></Relationships>`],
    // formats: 0 general, 1 the bold header, 2 a date, 3 text (a phone number keeps its first zero)
    ['xl/styles.xml', `<styleSheet ${ns}><numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy\\-mm\\-dd"/></numFmts><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="4"><xf numFmtId="0" xfId="0"/><xf numFmtId="0" fontId="1" xfId="0" applyFont="1"/><xf numFmtId="164" xfId="0" applyNumberFormat="1"/><xf numFmtId="49" xfId="0" applyNumberFormat="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>`],
    ['xl/worksheets/sheet1.xml', `<worksheet ${ns}><cols>${columns.map((c, i) => `<col min="${i + 1}" max="${i + 1}" width="24" style="${c.date ? 2 : 3}" customWidth="1"/>`).join('')}</cols><sheetData><row r="1">${columns.map((c, i) => cellText(i, 1, c.label, 1)).join('')}</row>${filled.map((r, n) => `<row r="${n + 2}">${r.map((v, i) => cellText(i, n + 2, v, 3)).join('')}</row>`).join('')}</sheetData>${checks.length ? `<dataValidations count="${checks.length}">${checks.join('')}</dataValidations>` : ''}</worksheet>`],
    ['xl/worksheets/sheet2.xml', `<worksheet ${ns}><sheetData>${listRows.join('')}</sheetData></worksheet>`],
  ];
  return zip(files.map(([n, x]) => [n, new TextEncoder().encode(head + x)]));
}

function crc(b: Uint8Array): number {
  let c = ~0;
  for (const x of b) {
    c ^= x;
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (c & 1 ? 0xedb88320 : 0);
  }
  return ~c >>> 0;
}

/** A zip that stores its files as they are. */
function zip(files: [string, Uint8Array][]): Uint8Array {
  const parts: Uint8Array[] = [];
  const index: Uint8Array[] = [];
  let at = 0;
  for (const [name, data] of files) {
    const n = new TextEncoder().encode(name);
    const common = new DataView(new ArrayBuffer(26));
    common.setUint16(0, 20, true);
    common.setUint16(8, 0x21, true); // 1 January 1980: a template has no date of its own
    common.setUint32(10, crc(data), true);
    common.setUint32(14, data.length, true);
    common.setUint32(18, data.length, true);
    common.setUint16(22, n.length, true);
    const c = new Uint8Array(common.buffer);
    const entry = new Uint8Array(46 + n.length);
    entry.set([0x50, 0x4b, 1, 2, 20, 0]);
    entry.set(c, 6);
    new DataView(entry.buffer).setUint32(42, at, true);
    entry.set(n, 46);
    index.push(entry);
    for (const p of [Uint8Array.of(0x50, 0x4b, 3, 4), c, n, data]) parts.push(p), (at += p.length);
  }
  const size = index.reduce((s, x) => s + x.length, 0);
  const end = new DataView(new ArrayBuffer(22));
  end.setUint32(0, 0x06054b50, true);
  end.setUint16(8, files.length, true);
  end.setUint16(10, files.length, true);
  end.setUint32(12, size, true);
  end.setUint32(16, at, true);
  const all = [...parts, ...index, new Uint8Array(end.buffer)];
  const out = new Uint8Array(at + size + 22);
  let p = 0;
  for (const x of all) out.set(x, p), (p += x.length);
  return out;
}
