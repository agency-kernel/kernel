// A list's looks from the walkthrough (G-PCL-3, G-PCL-4, G-PCL-6), on the native door and in the contract: a row
// action can hide while the row refuses it; the empty state takes an icon and a title above its line; a pill column
// takes a value -> icon map and draws an outlined pill with that icon. The web door is tested in the browser
// (test/e2e/table-pcl.spec.ts).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement as h } from 'react';
import { TableProps } from '@s4/schema';
import { actionOffered, cardBadgeIcons, iconFor } from '@s4/runtime';
import { html, recordsCtx, textOf } from './native-render.ts';

const { RecordsListView } = await import('../../native/src/blocks/records/table.tsx');

const ROWS = [
  { id: 'r1', number: 'INV-1', status: 'open', can: { 'invoice.pay': true } },
  { id: 'r2', number: 'INV-2', status: 'paid', can: { 'invoice.pay': false } },
];
const META = {
  entity: 'invoice',
  label: 'Invoice',
  fields: [{ name: 'number', type: 'string', nullable: false, required: true, label: 'Number', rules: {}, options: [] }],
  states: [
    { value: 'open', label: 'Open' },
    { value: 'paid', label: 'Paid' },
  ],
  status_field: 'status',
  commands: {},
} as any;
const controls = { q: '', setQ() {}, filters: {}, setFilter() {}, sort: '', setSort() {}, page: 0, setPage() {}, view: 'table', setView() {} } as any;
const data = (rows: any[]) => ({ res: { rows, can: {}, total: rows.length }, loading: false, error: null }) as any;
const node = (props: Record<string, unknown>) => ({ id: 'list', block: 'table@2', props: { query: 'q.invoices', columns: ['number', { field: 'status', format: 'pill' }], ...props }, actions: [] });
const list = (props: Record<string, unknown>, rows = ROWS, width = 1000) => html(h(RecordsListView, { node: node(props), ctx: recordsCtx(), meta: META, data: data(rows), controls, width }));
/** The markup of one row (table row or card), from its test id up to the next row's. */
const rowOf = (out: string, id: string) => out.split(/data-testid="row-/).find((p) => p.startsWith(`${id}"`)) ?? '';

const PAY = { kind: 'command', command: 'invoice.pay', label: 'Pay' };

test('G-PCL-3: the contract takes when_unavailable hide or disable on a row action, nothing else', () => {
  const base = { query: 'q.x', columns: ['name'] };
  for (const w of ['hide', 'disable']) assert.ok(TableProps.safeParse({ ...base, row_actions: [{ command: 'c.x', when_unavailable: w }] }).success, w);
  assert.ok(!TableProps.safeParse({ ...base, row_actions: [{ command: 'c.x', when_unavailable: 'grey' }] }).success);
});

test('G-PCL-3: a command the row refuses is offered unless it hides then; other actions always are', () => {
  const hide = { ...PAY, when_unavailable: 'hide' };
  assert.equal(actionOffered(hide, ROWS[0]), true);
  assert.equal(actionOffered(hide, ROWS[1]), false, 'G-PCL-3 HIDDEN WHEN REFUSED');
  assert.equal(actionOffered(hide, { id: 'x' } as any), false, 'no flag is a refusal');
  assert.equal(actionOffered(PAY, ROWS[1]), true, 'the default keeps it (disabled)');
  assert.equal(actionOffered({ ...PAY, when_unavailable: 'disable' }, ROWS[1]), true);
  assert.equal(actionOffered({ kind: 'route', when_unavailable: 'hide' } as any, ROWS[1]), true);
});

test('G-PCL-3 native: a hiding action is left out of the row that refuses it, a default one stays disabled', () => {
  for (const width of [1000, 360]) {
    const hidden = list({ row_actions: [{ ...PAY, when_unavailable: 'hide' }] }, ROWS, width);
    assert.match(textOf(rowOf(hidden, 'r1')), /Pay/, `${width}: the row that may pay shows it`);
    assert.doesNotMatch(textOf(rowOf(hidden, 'r2')), /Pay/, `G-PCL-3 NATIVE HIDES THE REFUSED ACTION at ${width}`);
    assert.doesNotMatch(textOf(rowOf(hidden, 'r2')), /Not possible while/, `${width}: no reason for a hidden action`);
    const kept = list({ row_actions: [PAY] }, ROWS, width);
    assert.match(textOf(rowOf(kept, 'r2')), /Pay/, `${width}: disabled by default`);
    assert.match(textOf(rowOf(kept, 'r2')), /Not possible while Paid/, `${width}: with its reason`);
  }
});

test('G-PCL-4: the empty state takes a registry icon and a title beside its label', () => {
  const base = { query: 'q.x', columns: ['name'] };
  assert.ok(TableProps.safeParse({ ...base, empty: { label: 'No invoices', title: 'All clear', icon: 'receipt' } }).success);
  assert.ok(!TableProps.safeParse({ ...base, empty: { title: 'x' } }).success, 'the label stays required');
});

test('G-PCL-4 native: an empty list draws its icon and title above its line', () => {
  const out = list({ empty: { label: 'Invoices you create appear here', title: 'No invoices yet', icon: 'receipt' } }, []);
  assert.match(out, /data-testid="empty-icon-receipt"/, 'G-PCL-4 NATIVE EMPTY ICON');
  assert.match(out, /data-testid="empty-title"/, 'G-PCL-4 NATIVE EMPTY TITLE');
  assert.match(textOf(out), /No invoices yet Invoices you create appear here/, 'the title above the line');
  const plain = list({ empty: { label: 'Nothing to pay' } }, []);
  assert.doesNotMatch(plain, /empty-title|empty-icon/, 'only the line without them');
  assert.match(textOf(plain), /Nothing to pay/);
});

test('G-PCL-6: an icon map gives a known registry icon for a value it names, nothing otherwise', () => {
  assert.equal(iconFor({ open: 'clock', paid: 'check' }, 'paid'), 'check');
  assert.equal(iconFor({ open: 'clock' }, 'paid'), null);
  assert.equal(iconFor({ open: 'not-an-icon' }, 'open'), null, 'an unknown icon draws nothing');
  assert.equal(iconFor(undefined, 'open'), null);
  assert.equal(iconFor({ toString: 'check' }, 'toString'), 'check', 'own keys only, as the tone map');
  assert.equal(iconFor({}, 'toString'), null);
  const base = { query: 'q.x' };
  assert.ok(TableProps.safeParse({ ...base, columns: [{ field: 'status', format: 'pill', tone_map: { paid: 'success' }, icon_map: { paid: 'check' } }] }).success);
  assert.ok(!TableProps.safeParse({ ...base, columns: [{ field: 'status', format: 'pill', icon_map: { paid: 7 } }] }).success, 'an icon is a name');
});

test('G-PCL-6 native: a pill value the icon map names is an outlined pill with its icon, in its tone', () => {
  const columns = ['number', { field: 'status', format: 'pill', tone_map: { paid: 'success' }, icon_map: { paid: 'check' } }];
  const out = list({ columns });
  const paid = rowOf(out, 'r2');
  assert.match(paid, /data-testid="pill-icon-check"/, 'G-PCL-6 NATIVE OUTLINED PILL');
  assert.match(paid, /border-top-width:1px/, 'outlined: a border');
  assert.doesNotMatch(rowOf(out, 'r1'), /pill-icon-/, 'a value the map lacks keeps the plain pill');
});

test('G-PCA-20: a card badge takes its column icon map, as the table cell does (outlined pill with its icon)', () => {
  const columns = ['number', { field: 'status', format: 'pill', tone_map: { paid: 'success' }, icon_map: { paid: 'check' } }];
  assert.equal(cardBadgeIcons('status', columns), (columns[1] as any).icon_map);
  assert.equal(cardBadgeIcons('number', columns), undefined, 'a column without a map: none');
  assert.equal(cardBadgeIcons('status', undefined), undefined);
  const out = list({ columns, card: { title: 'number', badge: 'status' } }, ROWS, 360);
  assert.match(rowOf(out, 'r2'), /data-testid="pill-icon-check"/, 'G-PCA-20 NATIVE CARD BADGE ICON');
  assert.doesNotMatch(rowOf(out, 'r1'), /pill-icon-/, 'a value the map lacks keeps the plain pill');
});
