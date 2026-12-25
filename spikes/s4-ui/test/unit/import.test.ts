// import@1 (block B5): the template is the export's header row; the browser parses what a spreadsheet saves; rows
// map to create items by header label or field name, closed-list cells by option label or value; a file over the
// limit sends nothing; the bulk job is read until it settles; the block goes only with its create command.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, IMPORT_MAX_ROWS, type ScreenDoc } from '@s4/schema';
import type { BulkJob, EntityMeta } from '@s4/runtime';
import { cell, mapRows, parse, parseCsv, refIndex, sheetColumns, template } from '../../web/src/blocks/import/csv.ts';
import { isXlsx, readXlsx, writeTemplate } from '../../web/src/blocks/import/sheet.ts';
import { runJob } from '../../web/src/blocks/bulk-bar/client.ts';
import { bundleFor, core } from './helpers.ts';

const META = {
  entity: 'e',
  label: 'E',
  states: [],
  commands: {},
  fields: [
    { name: 'last_name', type: 'text', label: 'Last name', nullable: false, required: true, rules: {}, options: [] },
    { name: 'level', type: 'text', label: 'Level', nullable: false, required: true, rules: {}, options: [{ value: 'primary', label: 'Primary school' }, { value: 'middle', label: 'Middle school' }] },
    { name: 'size', type: 'int', label: 'Size, in cm', nullable: true, required: false, rules: {}, options: [] },
  ],
} as unknown as EntityMeta;
const FIELDS = ['last_name', 'level', 'size'];

test('the template is the export header row: labels in order, quoted where needed', () => {
  assert.equal(template(FIELDS, META), 'Last name,Level,"Size, in cm"\r\n');
  assert.equal(cell('=HYPERLINK("x")'), `"'=HYPERLINK(""x"")"`, 'a formula is defused');
  assert.equal(cell('+1'), "'+1");
  assert.equal(cell('plain'), 'plain');
});

test('parse: quotes, doubled quotes, line breaks in quotes, CRLF, a BOM, `;` files, blank lines', () => {
  assert.deepEqual(parse('﻿a,b\r\n"x, y","say ""hi"""\r\n\r\n"multi\nline",2\n'), [
    ['a', 'b'],
    ['x, y', 'say "hi"'],
    ['multi\nline', '2'],
  ]);
  assert.deepEqual(parse('a;b\n1;2'), [
    ['a', 'b'],
    ['1', '2'],
  ]);
  assert.deepEqual(parse(''), []);
});

test('rows map by label or field name; options by label or value; ints typed; empty cells left out', () => {
  const rows = parse('LAST NAME,level,Size, in cm,Shoe size\nDoe,Middle school,,\nRoe,primary,140,9\n');
  // "Size, in cm" unquoted splits in two: the header stays unknown rather than guessed
  const m = mapRows(parse('Last name,level,"Size, in cm",Shoe\nDoe,Middle school,,x\nRoe,primary,140,9\n'), FIELDS, META, { site_id: 's1', none: '' }, 50);
  assert.deepEqual(m.columns, ['last_name', 'level', 'size', null]);
  assert.deepEqual(m.problems, [{ row: 1, code: 'import.unknown_column', params: { column: 'Shoe' } }]);
  assert.deepEqual(m.items, [
    { row: 2, fields: { site_id: 's1', last_name: 'Doe', level: 'middle' } },
    { row: 3, fields: { site_id: 's1', last_name: 'Roe', level: 'primary', size: 140 } },
  ]);
  assert.ok(mapRows(rows, FIELDS, META, {}, 50).problems.some((p) => p.params.column === 'in cm'), 'an unquoted comma splits the header: the rest is reported');
  // an unknown option is sent as written: the server refuses it at that row
  assert.equal(mapRows(parse('level\nkindergarten'), FIELDS, META, {}, 50).items[0].fields.level, 'kindergarten');
});

test('fixed values go with every row and win over a column naming the same field', () => {
  const m = mapRows(parse('Last name,Level\nDoe,primary\n'), FIELDS, META, { level: 'middle', site_id: 's1' }, 50);
  assert.deepEqual(m.columns, ['last_name', null], 'the fixed field is not a column');
  assert.deepEqual(m.problems, [{ row: 1, code: 'import.unknown_column', params: { column: 'Level' } }]);
  assert.deepEqual(m.items, [{ row: 2, fields: { level: 'middle', site_id: 's1', last_name: 'Doe' } }]);
});

test('a file over the limit sends nothing; an empty file says so', () => {
  const body = Array.from({ length: 51 }, (_, i) => `n${i},primary`).join('\n');
  const m = mapRows(parse(`last_name,level\n${body}`), FIELDS, META, {}, IMPORT_MAX_ROWS);
  assert.equal(IMPORT_MAX_ROWS, 50);
  assert.deepEqual(m.items, []);
  assert.equal(m.problems.at(-1)?.code, 'import.too_many_rows');
  assert.equal(mapRows(parse(`last_name,level\n${Array.from({ length: 50 }, () => 'n,primary').join('\n')}`), FIELDS, META, {}, 50).items.length, 50);
  assert.equal(mapRows([], FIELDS, META, {}, 50).problems[0].code, 'import.empty');
});

test('a bulk job is read until it settles; a refused submit comes back as is', async () => {
  const states = ['pending', 'running', 'done'];
  const job = (i: number): BulkJob => ({ id: 'j1', entity: 'e', command: 'create', state: states[i], total: 2, processed: i, results: [] });
  let reads = 0;
  const seen: string[] = [];
  const r = await runJob({ bulk: async () => ({ ok: true, job: job(0) }), bulkJob: async () => ({ ok: true, job: job(++reads) }) } as any, 'e', 'create', [{ fields: {} }], { wait: async () => {}, onProgress: (j) => seen.push(j.state) });
  assert.ok(r.ok);
  assert.deepEqual(seen, ['pending', 'running', 'done']);
  const no = await runJob({ bulk: async () => ({ ok: false, error: { code: 'access.command_denied', params: {} } }) } as any, 'e', 'create', []);
  assert.deepEqual(no, { ok: false, error: { code: 'access.command_denied', params: {} } });
});

test('schema and pruning: the import goes only with its create command', () => {
  const s = BLOCK_PROPS['import@1'];
  assert.ok(s.safeParse({ command: 'learner.create', fields: ['last_name'] }).success);
  assert.ok(!s.safeParse({ command: 'learner.create', fields: [] }).success);
  assert.ok(!s.safeParse({ command: 'learner.create', fields: ['a'], max_rows: 5001 }).success);
  const t = 'oakridge-tutoring';
  const add = (f: any) => f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'imp', block: 'import@1', props: { command: 'learner.create', fields: ['last_name', 'first_name', 'level'] } });
  const has = (b: any, roles: string[]) => {
    let found = false;
    walkDoc((compileScreen(b, { roles, size: 'large', client: core.clients[0], locale: 'en', route: 'page.learners' }).doc as ScreenDoc).root, (n) => n.type === 'block' && n.id === 'imp' && (found = true));
    return found;
  };
  const b = bundleFor(t, add);
  assert.deepEqual(b.errors, []);
  assert.equal(has(b.bundle, ['manager']), true);
  assert.equal(has(b.bundle, ['coordinator']), false, 'coordinators may not create learners');
});

/** A workbook as Excel writes one: deflated parts, shared strings, a date as a number with a date format, a blank row. */
const deflated = async (files: Record<string, string>): Promise<Uint8Array> => {
  const { deflateRawSync, crc32 } = await import('node:zlib');
  const body: Buffer[] = [];
  const index: Buffer[] = [];
  let at = 0;
  for (const [name, xml] of Object.entries(files)) {
    const packed = deflateRawSync(Buffer.from(xml));
    const h = Buffer.alloc(26);
    h.writeUInt16LE(20, 0), h.writeUInt16LE(8, 4), h.writeUInt32LE(crc32(xml), 10), h.writeUInt32LE(packed.length, 14), h.writeUInt32LE(Buffer.byteLength(xml), 18), h.writeUInt16LE(name.length, 22);
    const place = Buffer.alloc(14);
    place.writeUInt32LE(at, 10);
    index.push(Buffer.from([0x50, 0x4b, 1, 2, 20, 0]), h, place, Buffer.from(name));
    const local = Buffer.concat([Buffer.from([0x50, 0x4b, 3, 4]), h, Buffer.from(name), packed]);
    body.push(local), (at += local.length);
  }
  const dir = Buffer.concat(index);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0), end.writeUInt16LE(Object.keys(files).length, 10), end.writeUInt32LE(dir.length, 12), end.writeUInt32LE(at, 16);
  return new Uint8Array(Buffer.concat([...body, dir, end]));
};
const BOOK = (rows: string, more: Record<string, string> = {}) =>
  deflated({
    'xl/workbook.xml': '<workbook><workbookPr/><sheets><sheet name="People" sheetId="4" r:id="rId9"/><sheet name="Other" sheetId="1" r:id="rId1"/></sheets></workbook>',
    'xl/_rels/workbook.xml.rels': '<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/><Relationship Id="rId9" Target="worksheets/sheet7.xml"/></Relationships>',
    'xl/sharedStrings.xml': '<sst><si><t>Last name</t></si><si><r><t>O&apos;</t></r><r><t xml:space="preserve">Neil &amp; co</t></r></si></sst>',
    'xl/styles.xml': '<styleSheet><numFmts count="1"><numFmt numFmtId="170" formatCode="[$-40C]d\\ mmmm\\ yyyy"/></numFmts><cellXfs count="3"><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="170"/></cellXfs></styleSheet>',
    'xl/worksheets/sheet7.xml': `<worksheet><sheetData>${rows}</sheetData></worksheet>`,
    ...more,
  });

test('an Excel file: its first sheet, shared text, dates by their format, gaps between cells, rows numbered as in the file', async () => {
  const b = await BOOK('<row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="inlineStr"><is><t>Born</t></is></c></row><row r="2"/><row r="4"><c r="A4" t="s"><v>1</v></c><c r="B4"><v>42</v></c><c r="C4" s="1"><v>40603</v></c><c r="D4" s="2"><v>40603.5</v></c><c r="E4" t="b"><v>1</v></c></row>');
  assert.ok(isXlsx(b));
  assert.deepEqual(await readXlsx(b), { rows: [['Last name', '', 'Born'], ["O'Neil & co", '42', '2011-03-01', '2011-03-01', 'true']], at: [1, 4] });
  const m = mapRows((await readXlsx(b)).rows, FIELDS, META, {}, 50, {}, [1, 4]);
  assert.equal(m.items[0].row, 4, 'the row the reader sees in Excel');
  assert.deepEqual(parseCsv('a,b\n\n1,2\n').at, [1, 3], 'a blank CSV line keeps its number too');
});

test('a file that is no workbook, or unpacks to too much, is refused by name', async () => {
  const refused = (b: Uint8Array) => readXlsx(b).then(() => 'read', (e) => e.code);
  assert.equal(await refused(Uint8Array.of(0x50, 0x4b, 3, 4, 0, 0)), 'import.unreadable');
  assert.equal(await refused((await BOOK('<row/>')).slice(0, 300)), 'import.unreadable');
  assert.equal(await refused(await BOOK('<row r="1"><c r="ZZZZZZ1"><v>1</v></c></row>')), 'import.unreadable', 'a cell beyond the sheet');
  assert.equal(await refused(await BOOK(' '.repeat(51 * 1024 * 1024))), 'import.too_large', 'UNPACKED WITHOUT A LIMIT');
  const far = (rows: number) => BOOK(Array.from({ length: rows }, (_, i) => `<row r="${i + 1}"><c r="XFD${i + 1}"><v>1</v></c></row>`).join(''));
  const small = await far(1000);
  assert.ok(small.length < 20_000, `a small file: ${small.length} bytes`);
  assert.equal(await refused(small), 'import.too_large', 'EMPTY CELLS WITHOUT A LIMIT');
  assert.equal(await refused(await far(20)), 'read', 'a few far cells are read');
});

test('the Excel template: the labels, a drop-down under each closed list, and it reads back', async () => {
  const groups = refIndex([{ id: 'g1', name: 'Group <1>' }, { id: 'g2', name: 'Twice' }, { id: 'g3', name: 'twice' }], {});
  const meta = { ...META, fields: [...META.fields, { name: 'group_ids', type: 'json', label: 'Groups', options: [] }, { name: 'born', type: 'date', label: 'Born', options: [] }] } as unknown as EntityMeta;
  const columns = sheetColumns(['last_name', 'level', 'group_ids', 'born'], meta, { group_ids: groups });
  assert.deepEqual(columns.map((c) => c.options), [[], ['Primary school', 'Middle school'], ['Group <1>'], []], 'a name of two records is not offered');
  const b = writeTemplate(columns, 500);
  assert.deepEqual((await readXlsx(b)).rows, [['Last name', 'Level', 'Groups', 'Born']]);
  const all = new TextDecoder().decode(b);
  assert.match(all, /type="list" allowBlank="1" showErrorMessage="1" sqref="B2:B501"><formula1>Lists!\$B\$1:\$B\$2</);
  assert.match(all, /showErrorMessage="0" sqref="C2:C501"/, 'several values may be typed');
});

test('a reference column of several records takes several names; one unknown name leaves the row out', () => {
  const meta = { ...META, fields: [...META.fields, { name: 'group_ids', type: 'json', label: 'Groups', options: [] }] } as unknown as EntityMeta;
  const refs = { group_ids: refIndex([{ id: 'g1', name: 'Maths' }, { id: 'g2', name: 'Physics, advanced' }], {}) };
  const m = mapRows(parse('last_name;group_ids\nDoe;"Maths; Physics, advanced"\nRoe;"maths, Latin"\nPoe;Maths\n'), ['last_name', 'group_ids'], meta, {}, 50, refs);
  assert.deepEqual(m.items.map((x) => x.fields.group_ids), [['g1', 'g2'], ['g1']]);
  assert.deepEqual(m.problems, [{ row: 3, code: 'import.ref_unknown', params: { row: '3', field: 'group_ids', value: 'Latin' } }]);
});
