// The phone app draws the icons a page asks for, as the web does (kds-ni-1): each in the page's text colour, or in the
// colour of what it belongs to (a pill's or a choice's tone).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement as h } from 'react';
import { compileTheme } from '@s4/compiler';
import { toneValue } from '@s4/runtime';
import { core } from './helpers.ts';
import { html, recordsCtx } from './native-render.ts';
const { NativeChooser } = await import('../../web/src/blocks/chooser/native.tsx');
const { NativeModeSwitch } = await import('../../web/src/blocks/mode-switch/native.tsx');
const { Formatted } = await import('../../native/src/blocks/kit.tsx');
const { RecordsListView } = await import('../../native/src/blocks/records/table.tsx');
const { TileView } = await import('../../native/src/blocks/records/tile.tsx');
const { SectionTitle, ThemeCtx } = await import('../../native/src/registry.tsx');

const theme = compileTheme(core.tokens, core.resolver, {}, 'dark', 'comfortable') as Record<string, string>;
const ctx = recordsCtx({ theme, api: { kind: 'records', queries: {}, decide: () => true }, scope: { params: {} } });
ctx.doc.route = 'page.a';
const node = (props: object) => ({ type: 'block', id: 'n', props, actions: [] }) as any;
const res = { res: { rows: [{ id: '1', number: 'INV-1', value: 3, can: {} }], can: {}, total: 1 }, loading: false, error: null } as any;
const controls = { q: '', setQ() {}, filters: {}, setFilter() {}, sort: '', setSort() {}, page: 0, setPage() {}, view: 'table', setView() {} } as any;
/** The stroke of every icon drawn. */
const strokes = (el: any) => [...html(h(ThemeCtx.Provider, { value: theme }, el)).matchAll(/<svg[^>]* stroke="([^"]+)"/g)].map((m) => m[1]);

test('an icon has the colour and size of its place, and a linked cell keeps its icon and second line', () => {
  const shown = { ...theme, 'section.title.background': '#101828', 'section.title.text': '#ffffff', 'tile.icon.size': '40px', 'tile.icon.icon': '#b4441f' };
  const draw = (el: any) => html(h(ThemeCtx.Provider, { value: shown }, el));
  assert.match(draw(h(SectionTitle, { node: { label: 'Bills', title: { icon: 'receipt' } } as any, ctx })), /<svg[^>]* stroke="#ffffff"/, 'THE ICON READS ON ITS BAR');
  const tile = draw(h(TileView, { node: node({ query: 'q', label: 'Due', value: 'value', icon: 'chart' }), ctx, data: res }));
  assert.match(tile, /<svg[^>]* width="40"[^>]* stroke="#b4441f"/, 'THE TILE\'S OWN ICON TOKENS');
  const linked = node({ query: 'q', columns: [{ field: 'number', icon: 'receipt', secondary: 'value' }], row_action: { kind: 'route', route: 'page.a', args: {} } });
  const list = draw(h(RecordsListView, { node: linked, ctx, meta: null as any, data: res, controls, width: 1000 }));
  assert.equal(list.match(/<svg/g)?.length, 1, 'A LINKED CELL KEEPS ITS ICON');
  assert.match(list, /INV-1<\/a>.*>3</, 'and its second line');
});

test('a cell, a tile, a mode, a choice and a pill draw their icon on the phone', () => {
  const list = (icon: string) => h(RecordsListView, { node: node({ query: 'q', columns: [{ field: 'number', icon }] }), ctx, meta: null as any, data: res, controls, width: 1000 });
  const ink = theme['color.text.default'];
  const modes = (icon?: string) => [{ label: 'One', route: 'page.a', icon }, { label: 'Two', route: 'page.b', icon }];
  assert.deepEqual(strokes(list('receipt')), [ink], 'THE PHONE DRAWS THE ICON: a cell');
  assert.deepEqual(strokes(h(TileView, { node: node({ query: 'q', label: 'Due', value: 'value', icon: 'chart' }), ctx, data: res })), [ink], 'THE PHONE DRAWS THE ICON: a tile');
  assert.deepEqual(strokes(h(NativeModeSwitch, { node: node({ label: 'Mode', options: modes('calendar') }), ctx })), [theme['color.brand.text'], theme['color.brand.primary']], 'THE PHONE DRAWS THE ICON: a mode, in its label\'s colour');
  assert.deepEqual(strokes(h(NativeChooser, { node: node({ options: [{ id: 'a', label: 'A', icon: 'user', tone: 'danger', route: 'page.a' }] }), ctx })), [toneValue('danger', theme)], 'THE ICON HAS THE TONE OF ITS CHOICE');
  assert.deepEqual(strokes(h(Formatted, { v: 'paid', format: 'pill', ctx, tones: { paid: 'success' }, icons: { paid: 'check' } })), [toneValue('success', theme)], 'THE ICON HAS THE COLOUR OF ITS PILL');
  assert.deepEqual([strokes(list('no-such-icon')), strokes(h(NativeModeSwitch, { node: node({ label: 'Mode', options: modes() }), ctx }))], [[], []], 'an unknown name, and none, draw nothing');
});
