// import@1 (block B5): the template is the export's header row; the browser parses what a spreadsheet saves; rows
// map to create items by header label or field name, closed-list cells by option label or value; a file over the
// limit sends nothing; the bulk job is read until it settles; the block goes only with its create command.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, IMPORT_MAX_ROWS, type ScreenDoc } from '@s4/schema';
import type { BulkJob, EntityMeta } from '@s4/runtime';
import { cell, mapRows, parse, template } from '../../web/src/blocks/import/csv.ts';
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
  assert.ok(!s.safeParse({ command: 'learner.create', fields: ['a'], max_rows: 51 }).success);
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
