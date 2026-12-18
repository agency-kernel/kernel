// G-PCA-4: an import names a reference by the referenced record's label or code. The cell is looked up among the rows
// the reader may read; a name matching no record, or two, is reported at its row and the row is not sent.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { EntityMeta } from '@s4/runtime';
import { ImportProps } from '@s4/schema';
import { mapRows, parse, readRefRows, refIndex, type RefPage } from '../../web/src/blocks/import/csv.ts';

const META = {
  entity: 'learner',
  label: 'Learner',
  states: [],
  commands: {},
  fields: [
    { name: 'last_name', type: 'text', label: 'Last name', nullable: false, required: true, rules: {}, options: [] },
    { name: 'site_id', type: 'uuid', label: 'School', nullable: false, required: true, rules: {}, options: [], ref: 'org_unit' },
  ],
} as unknown as EntityMeta;
const SITES = [
  { id: 's-north', name: 'North School', code: 'N01' },
  { id: 's-south', name: 'South School', code: 'S01' },
  { id: 's-twin-a', name: 'Twin School', code: 'T01' },
  { id: 's-twin-b', name: 'Twin School', code: 'T02' },
];
const refs = { site_id: refIndex(SITES, { label: 'name', code: 'code' }) };
const map = (csv: string) => mapRows(parse(csv), ['last_name', 'site_id'], META, {}, 50, refs);

test('G-PCA-4: a reference cell names its record by label or code, case and spaces ignored', () => {
  const m = map('Last name,School\nDoe, north school \nRoe,S01\nPoe,t02\n');
  assert.deepEqual(
    m.items.map((x) => x.fields.site_id),
    ['s-north', 's-south', 's-twin-b'],
    'G-PCA-4: a school named by label or code is sent as its id',
  );
  assert.deepEqual(m.problems, []);
});

test('G-PCA-4: a name matching no readable record, or two, is reported at its row and the row is not sent', () => {
  const m = map('Last name,School\nDoe,North School\nRoe,Elsewhere\nPoe,Twin School\n');
  assert.deepEqual(m.items.map((x) => x.row), [2], 'G-PCA-4: only the row naming one school is sent');
  assert.deepEqual(
    m.problems.map((x) => [x.row, x.code, x.params.value]),
    [
      [3, 'import.ref_unknown', 'Elsewhere'],
      [4, 'import.ref_ambiguous', 'Twin School'],
    ],
  );
});

test('G-PCA-4: an id the reader may read is taken as is; an id outside their rows is not', () => {
  const m = map('Last name,School\nDoe,s-south\nRoe,s-hidden\n');
  assert.deepEqual(m.items.map((x) => x.fields.site_id), ['s-south']);
  assert.deepEqual(m.problems.map((x) => x.code), ['import.ref_unknown']);
});

test('G-PCA-4: a fixed value still wins over a reference column', () => {
  const m = mapRows(parse('Last name,School\nDoe,South School\n'), ['last_name', 'site_id'], META, { site_id: 's-north' }, 50, refs);
  assert.equal(m.items[0].fields.site_id, 's-north');
});

test('G-PCA-4: the block declares a reference by its query, with an optional value, label and code', () => {
  const base = { command: 'learner.create', fields: ['last_name', 'site_id'] };
  assert.ok(ImportProps.safeParse({ ...base, refs: { site_id: { query: 'q.sites.list', label: 'name', code: 'code' } } }).success);
  assert.ok(!ImportProps.safeParse({ ...base, refs: { site_id: { label: 'name' } } }).success, 'a reference needs its query');
  assert.ok(!ImportProps.safeParse({ ...base, refs: { site_id: { query: 'q.sites.list', where: 'x' } } }).success);
});

// A server that clamps each page to 150 rows whatever is asked, and reports the total, as the records API does.
const server = (all: Record<string, unknown>[], extra: Partial<RefPage> = {}) => {
  const asked: number[] = [];
  const page = async (offset: number): Promise<RefPage> => (asked.push(offset), { rows: all.slice(offset, offset + 150), total: all.length, ...extra });
  return { page, asked };
};
const GROUPS = Array.from({ length: 201 }, (_, i) => ({ id: `g${i}`, name: i === 0 || i === 200 ? 'Riverside' : `Group ${i}` }));
const GMETA = { ...META, fields: [META.fields[0], { ...META.fields[1], name: 'group_id', label: 'Group', ref: 'group' }] } as unknown as EntityMeta;

test('G-PCA-4: the reference list is read page by page, so a duplicate name past the first page is still ambiguous', async () => {
  const s = server(GROUPS);
  const rows = await readRefRows(s.page, 1000, 'group_id');
  assert.ok(Array.isArray(rows) && rows.length === 201, 'G-PCA-4: every group is read, past one page');
  assert.deepEqual(s.asked, [0, 150], 'G-PCA-4: the next offset is the rows read so far (the server clamps the page)');
  const m = mapRows(parse('Last name,Group\nAna,Riverside\nBo,Group 199\n'), ['last_name', 'group_id'], GMETA, {}, 50, { group_id: refIndex(rows as Record<string, unknown>[], {}) });
  assert.deepEqual(m.items.map((x) => x.fields.group_id), ['g199'], 'G-PCA-4: a name past the first page resolves; a duplicate across pages is not sent');
  assert.deepEqual(m.problems.map((x) => x.code), ['import.ref_ambiguous'], 'G-PCA-4: the duplicate across pages is reported as ambiguous');
});

test('G-PCA-4: a list longer than the cap, or a refused query, refuses the column once and leaves out the rows that fill it', async () => {
  const long = await readRefRows(server(GROUPS).page, 200, 'group_id');
  assert.deepEqual(long, { refused: { code: 'import.ref_list_too_long', params: { row: '1', field: 'group_id', max: '200' } } }, 'G-PCA-4: never resolved from a partial list');
  const denied = await readRefRows(server(GROUPS, { rows: [], error: { code: 'access.query_denied', params: { query: 'groups' } } }).page, 1000, 'group_id');
  assert.ok(!Array.isArray(denied) && denied.refused.code === 'access.query_denied', "G-PCA-4: the query's own reason is kept");
  const m = mapRows(parse('Last name,Group\nAna,Riverside\nBo,\nCy,g3\n'), ['last_name', 'group_id'], GMETA, {}, 50, { group_id: denied as never });
  assert.deepEqual(m.items.map((x) => x.row), [3], 'G-PCA-4: only the row leaving the column empty is sent');
  assert.deepEqual(m.problems.map((x) => [x.row, x.code]), [[1, 'access.query_denied']], 'G-PCA-4: one problem for the column, not one per row');
});
