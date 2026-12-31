// Native blocks (native/src/blocks, lane KN-2): every block the web renderer has, the native renderer has too, on the
// same data doors (a web block with a records-API renderer has a native one); and each native records block renders
// its catalogue cases (web/src/blocks/<block>/examples.yaml, the same props the web block takes) with its states.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createElement as h } from 'react';
import { parse } from 'yaml';
import { loadCore } from '@s4/compiler';
import { BLOCK_PROPS } from '@s4/schema';
import { html, recordsCtx, STRINGS, textOf } from './native-render.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const { NATIVE_BLOCKS } = await import('../../native/src/registry.tsx');
const { RECORDS_BLOCKS } = await import('../../native/src/blocks/index.ts');
const { RecordsListView } = await import('../../native/src/blocks/records/table.tsx');
const { TileView } = await import('../../native/src/blocks/records/tile.tsx');
const { RowAction } = await import('../../native/src/blocks/kit.tsx');
const logic = await import('../../native/src/blocks/records/logic.ts');

/** The web registry's blocks, read from its source (importing it would load the DOM renderer): each block name and
 *  whether it has a separate records-API renderer (its entry, or the component it names, switches on the records door). */
function webBlocks(): Map<string, { records: boolean }> {
  const src = readFileSync(join(SPIKE, 'web/src/registry.tsx'), 'utf8');
  const body = /const ALL_BLOCKS: Registry\['blocks'\] = \{\n([\s\S]*?)\n\};/.exec(src)?.[1];
  assert.ok(body, 'the web registry declares ALL_BLOCKS');
  const out = new Map<string, { records: boolean }>();
  for (const m of body.matchAll(/^\s*'([a-z-]+@\d+)': (.+),$/gm)) {
    const [, name, expr] = m;
    const named = /^[A-Za-z]+$/.test(expr) ? new RegExp(`^const ${expr} = .*$`, 'm').exec(src)?.[0] ?? '' : '';
    // a records-only block (`recordsOnly(X)`) has one renderer; a dual one switches between its mock and records ones
    out.set(name, { records: !/recordsOnly/.test(expr) && /kind === 'records'/.test(`${expr}\n${named}`) });
  }
  assert.ok(out.size >= 20, `the scan found the web blocks (${out.size})`);
  return out;
}

/**
 * Blocks the web has and native does not have yet (name, or name + ' records' for the records door). Each one is a
 * KN-2 family still to land; the list may only shrink: an entry native already has fails, so it is removed when its
 * family lands. Empty when every usager block is native.
 */
const PENDING = new Set([
  'filter-bar@1',
  'saved-views@1',
  'settings@1',
  'directory@1',
  // the call page (f-video-call): web first; the native device test needs the app's camera module (K-VID follow-up)
  'video-call@1',
  // counts drawn as bars, a line or a donut: web only for now (the back office's dashboards); native has no drawing
  // yet (the icon rule below: one small dependency, decided with the native icon work), and no native client declares it
  'chart@1',
  // the person's own messages: native lands with the pupils' and parents' header bell (row f-bell-family, PC-M2)
  'inbox@1',
]);

// A block the app draws and its client list leaves out is sent as "needs a newer version of the app" (kds-native-blocks).
test('the newest app says it draws every block it draws, and no other', () => {
  const newest = loadCore().clients.filter((c) => c.platform !== 'web')[0];
  assert.deepEqual([...newest.blocks].sort(), [...NATIVE_BLOCKS].sort(), 'A BLOCK THE APP DRAWS IS NOT SENT TO IT');
});

test('every web block has a native block on the same data doors (or is a listed pending family)', () => {
  const missing: string[] = [];
  for (const [name, { records }] of webBlocks()) {
    if (!NATIVE_BLOCKS.includes(name)) missing.push(name);
    else if (records && !(name in RECORDS_BLOCKS)) missing.push(`${name} records`);
  }
  const unlisted = missing.filter((m) => !PENDING.has(m));
  assert.deepEqual(unlisted, [], 'a web block without its native block');
  const stale = [...PENDING].filter((p) => !missing.includes(p));
  assert.deepEqual(stale, [], 'a pending entry native already has: remove it from PENDING');
});

test('every native block takes the props contract of its web block', () => {
  for (const name of [...NATIVE_BLOCKS, ...Object.keys(RECORDS_BLOCKS)]) assert.ok(BLOCK_PROPS[name], `${name} has a props schema`);
  for (const name of Object.keys(RECORDS_BLOCKS)) assert.ok(NATIVE_BLOCKS.includes(name), `${name}: a records renderer is registered`);
});

// ---- table@2 on the records door, from its catalogue cases
const cases = (block: string) => parse(readFileSync(join(SPIKE, `web/src/blocks/${block}/examples.yaml`), 'utf8')).cases as { id: string; node: any }[];
const ROWS = [
  { id: 'r1', number: 'INV-1', payer: 'Ada Moss', amount: 120.5, status: 'open', stage: 'late', paid_count: 2, due_count: 5, can: { 'invoice.pay': true } },
  { id: 'r2', number: 'INV-2', payer: 'Ben Ode', amount: 80, status: 'paid', stage: 'done', paid_count: 5, due_count: 5, can: { 'invoice.pay': false } },
];
const META = {
  entity: 'invoice',
  label: 'Invoice',
  fields: [
    { name: 'payer', type: 'string', nullable: false, required: true, label: 'Payer', rules: {}, options: [] },
    { name: 'number', type: 'string', nullable: false, required: true, label: 'Number', rules: {}, options: [] },
  ],
  states: [
    { value: 'open', label: 'Open' },
    { value: 'paid', label: 'Paid' },
  ],
  status_field: 'status',
  commands: {},
} as any;
const controls = (over: Record<string, unknown> = {}) => ({ q: '', setQ() {}, filters: {}, setFilter() {}, sort: '', setSort() {}, page: 0, setPage() {}, view: 'table', setView() {}, ...over }) as any;
const data = (rows: any[], over: Record<string, unknown> = {}) => ({ res: { rows, can: {}, total: rows.length }, loading: false, error: null, ...over }) as any;
const list = (node: any, width: number, d = data(ROWS), c = controls()) => html(h(RecordsListView, { node, ctx: recordsCtx(), meta: META, data: d, controls: c, width }));

test('table@2 catalogue cases: valid props, a table when wide, cards on a phone, labels from the metadata', () => {
  const cs = cases('table');
  assert.ok(cs.length >= 3);
  for (const c of cs) {
    assert.ok(BLOCK_PROPS['table@2'].safeParse(c.node.props).success, c.id);
    const wide = list(c.node, 1000);
    assert.match(wide, /role="table"/, `${c.id}: a table at 1000`);
    assert.match(wide, /role="columnheader"/, c.id);
    const phone = list(c.node, 360);
    assert.doesNotMatch(phone, /role="table"/, `${c.id}: no table at 360`);
    assert.equal((phone.match(/role="listitem"/g) ?? []).length, 2, `${c.id}: one card per row`);
    for (const r of ROWS) assert.ok(textOf(wide).includes(String(r.number)), `${c.id}: ${r.number} shown`);
  }
  const twoLine = textOf(list(cs.find((c) => c.id === 'two-line')!.node, 1000));
  assert.ok(twoLine.includes('Payer'), 'the header label comes from the metadata');
  assert.ok(twoLine.includes('Ada Moss INV-1'), 'the secondary line follows the value');
  assert.ok(twoLine.includes('Open') && !twoLine.includes(' open '), 'the status shows its state label');
  assert.ok(/€|EUR/.test(twoLine), 'currency in the document currency');
  const formats = textOf(list(cs.find((c) => c.id === 'stacked-pills-counter-avatar-timeline')!.node, 1000));
  assert.ok(formats.includes('2/5') && formats.includes('5/5'), 'G-UIK-3: the counter draws x/y on native');
  assert.ok(formats.includes('late'), 'G-UIK-3: the stage shows on the second line');
  const unknownIcon = textOf(list(cs.find((c) => c.id === 'unknown-icon')!.node, 1000));
  assert.ok(unknownIcon.includes('INV-1'), 'an unknown icon draws nothing; the value stays');
});

test('table states: loading, empty (the block label first), error (the reason as an alert); never rows', () => {
  const node = cases('table')[0].node;
  const loading = list(node, 360, data([], { loading: true }));
  assert.match(loading, /aria-busy="true"/);
  assert.match(loading, /data-testid="block-loading"/);
  assert.match(textOf(list(node, 360, data([]))), /Nothing here yet/);
  const own = { ...node, props: { ...node.props, empty: { label: 'No invoices' } } };
  assert.match(textOf(list(own, 360, data([]))), /No invoices/);
  const failed = list(node, 360, data([], { error: { code: 'access.query_denied', params: { query: 'q.invoices.list' } } }));
  assert.match(failed, /role="alert"/);
  assert.match(textOf(failed), /You cannot see this list \(q\.invoices\.list\)\./);
  assert.doesNotMatch(failed, /Nothing here yet/, 'an error is not an empty list');
});

test('table controls: sort state on sortable headers, a pager over the page size, a row link on the first cell', () => {
  const node = { type: 'block', id: 'list', block: 'table@2', props: { query: 'q.invoices.list', page_size: 5, columns: [{ field: 'number', sort: true }, 'payer'], row_action: { kind: 'route', route: 'page.invoice', args: { id: 'row.id' } } } };
  const out = list(node, 1000, data(ROWS, { res: { rows: ROWS, can: {}, total: 12 } }), controls({ sort: '-number' }));
  assert.match(out, /aria-sort="descending"/);
  assert.match(out, /role="navigation"/);
  assert.match(textOf(out), /1–2 of 12/);
  assert.match(out, /href="#\/page\.invoice\?id=r1"/, 'the first cell links to the row route');
});

test('a row command not offered shows why, from the row state; an offered one is enabled', () => {
  const a = { kind: 'command', command: 'invoice.pay', label: 'Pay' };
  const off = html(h(RowAction, { a, ctx: recordsCtx(), row: ROWS[1], meta: META }));
  assert.match(textOf(off), /Not possible while Paid/);
  assert.match(off, /aria-disabled="true"|disabled=""/);
  const on = html(h(RowAction, { a, ctx: recordsCtx(), row: ROWS[0], meta: META }));
  assert.doesNotMatch(textOf(on), /Not possible/);
  assert.doesNotMatch(on, /aria-disabled="true"|disabled=""/);
});

// ---- tile@1 on the records door
test('tile@1 catalogue cases: the figure in its format, the label, the caption, the tone accent; error state', () => {
  const cs = cases('tile');
  assert.ok(cs.length >= 3);
  for (const c of cs) {
    assert.ok(BLOCK_PROPS['tile@1'].safeParse(c.node.props).success, c.id);
    const out = html(h(TileView, { node: c.node, ctx: recordsCtx(), data: data([{ value: 1234, can: {} }]) }));
    assert.match(out, new RegExp(`aria-label="${c.node.props.label}"`), c.id);
    assert.ok(textOf(out).includes(c.node.props.label), `${c.id}: label`);
    assert.ok(/1,234|1 234|1234|€/.test(textOf(out)), `${c.id}: value`);
    if (c.node.props.caption) assert.ok(textOf(out).includes(c.node.props.caption), `${c.id}: caption`);
  }
  const plain = cs.find((c) => c.id === 'plain')!.node;
  assert.match(textOf(html(h(TileView, { node: plain, ctx: recordsCtx(), data: data([]) }))), /…/, 'no row yet: a placeholder');
  const err = html(h(TileView, { node: plain, ctx: recordsCtx(), data: data([], { error: { code: 'access.query_denied', params: { query: 'q' } } }) }));
  assert.match(err, /role="alert"/);
});

test('a read that never reached the server shows the general error text, never its code; a known reason keeps its text', async () => {
  const { UNREACHABLE, ErrorState } = await import('../../native/src/blocks/kit.tsx');
  const ctx = recordsCtx({ s: (k: string, f?: string) => ({ ...STRINGS, 'state.error': 'Cannot show this now.' })[k] ?? f ?? k });
  const node = cases('table')[0].node;
  const plain = cases('tile').find((c) => c.id === 'plain')!.node;
  for (const out of [html(h(RecordsListView, { node, ctx, meta: META, data: data([], { error: UNREACHABLE }), controls: controls(), width: 360 })), html(h(TileView, { node: plain, ctx, data: data([], { error: UNREACHABLE }) }))]) {
    assert.match(out, /role="alert"/);
    assert.match(textOf(out), /Cannot show this now\./);
    assert.doesNotMatch(textOf(out), /network\.unreachable/);
  }
  // the pack's own text for a code still wins over the general one
  const meta = { fields: [], messages: { 'reason.network.unreachable': 'Offline: try again.' } } as any;
  assert.match(textOf(html(h(ErrorState, { ctx, error: UNREACHABLE, meta }))), /Offline: try again\./);
  // a tile passes its metadata on, as a detail or a form does
  assert.match(textOf(html(h(TileView, { node: plain, ctx, meta, data: data([], { error: UNREACHABLE }) }))), /Offline: try again\./, 'G37 TILE SHOWS THE PACK TEXT');
});

test("a block's query: its own, or the query of the page data entry it names", async () => {
  const { bindingQuery } = await import('../../runtime/src/host.tsx');
  const ctx = { doc: { data: { kpis: { query: 'q.learners.kpis' } } } };
  assert.equal(bindingQuery({ source: 'kpis' }, ctx), 'q.learners.kpis', 'G37 TILE META FROM ITS PAGE ENTRY');
  assert.equal(bindingQuery({ query: 'q.own' }, ctx), 'q.own');
  assert.equal(bindingQuery({ source: 'gone' }, ctx), undefined);
});

// ---- the shared logic
test('records logic: labels, columns picked by a view, range, sort cycle, cards threshold, tile tone', () => {
  assert.equal(logic.display(META, 'status', 'paid', undefined, 'en'), 'Paid');
  assert.equal(logic.labelOf({}, META, 'payer'), 'Payer');
  assert.equal(logic.labelOf({}, META, { field: 'payer', label: 'Who' }), 'Who');
  const cols = ['a', { field: 'b' }, 'c'];
  assert.deepEqual(logic.columnsFor(cols, '["c","a","zz"]'), ['c', 'a']);
  assert.deepEqual(logic.columnsFor(cols, '["zz"]'), cols, 'a view picking none keeps the configured columns');
  assert.deepEqual(logic.columnsFor(cols, 'not json'), cols);
  assert.equal(logic.rangeText('{from}–{to} of {total}', 1, 25, 3, 28), '26–28 of 28');
  assert.equal(logic.rangeText('{from}–{to} of {total}', 0, 25, 0, 0), '0–0 of 0');
  assert.equal(logic.nextSort('', 'x'), 'x');
  assert.equal(logic.nextSort('x', 'x'), '-x');
  assert.equal(logic.nextSort('-x', 'x'), 'x');
  assert.equal(logic.drawsCards('table', 479, 480), true);
  assert.equal(logic.drawsCards('table', 480, 480), false);
  assert.equal(logic.drawsCards('cards', 2000, 480), true);
  assert.equal(logic.drawsCards('table', null, 480), false);
  assert.equal(logic.tileTone('danger', 'brand'), 'danger');
  assert.equal(logic.tileTone('neutral', undefined), 'neutral');
  assert.equal(logic.reasonText((k, f) => f ?? k, { ...META, fields: [{ name: 'x', label: 'Ex' }], messages: { 'reason.r.too_long': '{field} is too long' } }, 'r.too_long', { field: 'x' }), 'Ex is too long');
});

test('no DOM in the native blocks: no document or window', () => {
  for (const f of ['kit.tsx', 'index.ts', 'records/logic.ts', 'records/table.tsx', 'records/tile.tsx']) {
    const src = readFileSync(join(SPIKE, 'native/src/blocks', f), 'utf8').replace(/\/\/.*$|\/\*[\s\S]*?\*\//gm, '');
    assert.doesNotMatch(src, /\b(document|window)\b/, f);
  }
});
