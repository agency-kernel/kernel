// k-dashboard-personal: a grid that declares `personal` is arranged by each person. The document holds the tiles the
// reader sees, which of them may be hidden, the spans of the sizes at its size class and the standard of the reader's
// role, cut to those tiles. The person's kept layout (a preference) can only order, size or hide those tiles: one it
// names that the document does not hold never shows, one it does not name comes in where the standard puts it, and
// a tile that may not be hidden always shows. The compiler refuses a personal grid that names an unknown tile or
// role, leaves a tile out of a standard that may not be hidden, or holds more than its tiles.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { Page, PERSONAL_TILES_MAX, TILE_SPANS, type DocPersonal, type ScreenDoc } from '@s4/schema';
import { arrange, dashboardKey, decodeLayout, dropTile, encodeLayout, keepOthers, shiftTile, standardLayout, type Tile } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';
import { DASH, tile } from './dashboard-fixture.ts';
import { readFileSync } from 'node:fs';
import { parse } from 'yaml';

const clientOf = (id: string) => core.clients.find((c) => c.id === id)!;
const PERSONAL = { hideable: ['invoices', 'hours', 'left'], standard: { coordinator: [{ id: 'hours', size: 'large' }, { id: 'visits' }] } };
const built = (personal: any = PERSONAL) => bundleFor('northwind-care', (f: any) => void (f.pages['page.dash'] = DASH(personal)));
const grid = (roles: string[], size: any = 'expanded', personal: any = PERSONAL) => {
  const { bundle, errors } = built(personal);
  assert.deepEqual(errors, []);
  const doc = compileScreen(bundle, { roles, size, client: clientOf('web-1'), locale: 'en', route: 'page.dash' }).doc as ScreenDoc;
  return doc.root as any;
};
const ids = (g: any) => g.children.map((c: any) => c.id);
const P = (o: Partial<DocPersonal> = {}): DocPersonal => ({ hideable: ['b', 'c'], spans: { small: 3, medium: 6, large: 12 }, standard: null, ...o });
const view = (t: Tile[]) => t.map((x) => `${x.id}${x.size ? ':' + x.size[0] : ''}${x.shown ? '' : '-'}`).join(' ');

test('DASHBOARD: the contract is closed: known sizes, a role per standard, no other key', () => {
  const ok = (personal: any) => Page.safeParse(DASH(personal)).success;
  assert.ok(ok(PERSONAL));
  assert.ok(ok({}), 'nothing declared: the page order, nothing hideable');
  assert.ok(!ok({ ...PERSONAL, standard: { coordinator: [{ id: 'hours', size: 'huge' }] } }), 'A SIZE IS SMALL, MEDIUM OR LARGE');
  assert.ok(!ok({ ...PERSONAL, pinned: ['hours'] }), 'no other key');
  assert.ok(!ok({ standard: { coordinator: Array.from({ length: PERSONAL_TILES_MAX + 1 }, () => ({ id: 'hours' })) } }), 'a standard holds at most the tiles allowed');
});

test('DASHBOARD: the document holds the tiles the reader sees and the standard of their role, cut to them', () => {
  const co = grid(['coordinator']);
  assert.deepEqual(ids(co), ['visits', 'invoices', 'hours'], 'a carer-only tile is not in a coordinator document');
  assert.deepEqual(co.personal.standard, [{ id: 'hours', size: 'large' }, { id: 'visits' }], 'THE STANDARD OF THE READER ROLE');
  assert.deepEqual(co.personal.hideable, ['invoices', 'hours'], 'HIDEABLE CUT TO THE TILES SEEN');
  const carer = grid(['carer']);
  assert.deepEqual(ids(carer), ['left', 'hours']);
  assert.equal(carer.personal.standard, null, 'NO STANDARD FOR A ROLE WITHOUT ONE');
  assert.deepEqual(carer.personal.hideable, ['hours', 'left']);
  assert.deepEqual(grid(['carer', 'coordinator']).personal.standard?.map((t: any) => t.id), ['hours', 'visits'], 'two roles: the first standard declared that the reader holds');
});

test('DASHBOARD: a standard never names a tile the reader may not see', () => {
  const g = grid(['carer'], 'expanded', { hideable: ['visits', 'invoices', 'hours', 'left'], standard: { carer: [{ id: 'invoices' }, { id: 'hours' }, { id: 'left' }] } });
  assert.deepEqual(g.personal.standard, [{ id: 'hours' }, { id: 'left' }], 'A DENIED TILE IS CUT FROM THE STANDARD');
});

test('DASHBOARD: the sizes take the spans of the document size class', () => {
  for (const size of ['compact', 'expanded', 'xlarge'] as const) {
    const g = grid(['coordinator'], size);
    assert.deepEqual(g.personal.spans, { small: TILE_SPANS.small[size], medium: TILE_SPANS.medium[size], large: TILE_SPANS.large[size] }, size);
  }
  assert.equal(TILE_SPANS.small.compact, 6, 'two small tiles a row on a phone');
});

test('DASHBOARD: the compiler refuses unknown tiles and roles, a left-out tile that may not be hidden, too many tiles', () => {
  const codes = (personal: any, edit?: (p: any) => void) =>
    bundleFor('northwind-care', (f: any) => {
      f.pages['page.dash'] = DASH(personal);
      edit?.(f.pages['page.dash']);
    }).errors.map((e) => `${e.code}:${e.params.tile ?? e.params.role ?? e.params.count ?? ''}`);
  assert.deepEqual(codes(PERSONAL), []);
  assert.ok(codes({ hideable: ['nope'] }).includes('ui.dashboard.unknown_tile:nope'), 'AN UNKNOWN HIDEABLE TILE IS REFUSED');
  assert.ok(codes({ standard: { coordinator: [{ id: 'nope' }] }, hideable: ['visits', 'invoices', 'left', 'hours'] }).includes('ui.dashboard.unknown_tile:nope'), 'AN UNKNOWN STANDARD TILE IS REFUSED');
  assert.ok(codes({ ...PERSONAL, standard: { auditor: [{ id: 'hours' }] } }).includes('ui.dashboard.unknown_role:auditor'), 'AN UNDECLARED ROLE IS REFUSED');
  assert.ok(codes({ standard: { coordinator: [{ id: 'hours' }] }, hideable: ['invoices', 'left'] }).includes('ui.dashboard.not_hideable:visits'), 'A LEFT OUT TILE THAT MAY NOT BE HIDDEN IS REFUSED');
  assert.ok(codes({ ...PERSONAL, standard: { coordinator: [{ id: 'hours' }, { id: 'hours' }, { id: 'visits' }] } }).includes('ui.dashboard.tile_twice:hours'), 'A TILE TWICE IN A STANDARD IS REFUSED');
  const many = (p: any) => (p.layout.children = Array.from({ length: PERSONAL_TILES_MAX + 1 }, (_, i) => tile(`t${i}`, 'q.me.profile', 'Hours', 'hours_week')));
  assert.ok(codes({}, many).includes(`ui.dashboard.too_many_tiles:${PERSONAL_TILES_MAX + 1}`), 'TOO MANY TILES ARE REFUSED');
  const repeat = (p: any) => p.layout.children.push({ type: 'repeat', id: 'rows', source: 'x', template: tile('r', 'q.me.profile', 'Hours', 'hours_week') });
  assert.ok(codes({}, repeat).includes('ui.dashboard.tile_not_block:rows'), 'A REPEAT IS NO TILE OF ITS OWN');
});

test('DASHBOARD: the standard layout: the role order and sizes, then left-out tiles hidden; else the page order', () => {
  assert.equal(view(standardLayout(['a', 'b', 'c'], P())), 'a b c', 'no standard: the page order, all shown');
  assert.equal(view(standardLayout(['a', 'b', 'c'], P({ standard: [{ id: 'c', size: 'large' }, { id: 'a' }] }))), 'c:l a b-', 'LEFT OUT STARTS HIDDEN');
  assert.equal(view(standardLayout(['a', 'b', 'c'], P({ hideable: ['c'], standard: [{ id: 'c' }] }))), 'c a b', 'a tile that may not be hidden shows');
});

test('DASHBOARD: a kept layout orders, sizes and hides only the tiles the document holds', () => {
  const kept: Tile[] = [
    { id: 'z', size: 'large', shown: true },
    { id: 'c', size: 'small', shown: true },
    { id: 'b', size: null, shown: false },
    { id: 'a', size: null, shown: false },
  ];
  assert.equal(view(arrange(['a', 'b', 'c'], P({ hideable: ['a', 'b', 'c'] }), kept)), 'c:s b- a-', 'A KEPT TILE NOT IN THE DOCUMENT NEVER SHOWS');
  assert.equal(view(arrange(['a', 'b', 'c'], P(), kept.slice(1))), 'c:s b- a', 'A TILE THAT MAY NOT BE HIDDEN SHOWS, WHATEVER IS KEPT');
  assert.equal(view(arrange(['a', 'b', 'c', 'd'], P({ standard: [{ id: 'a' }, { id: 'd' }, { id: 'b' }, { id: 'c' }] }), [{ id: 'c', size: null, shown: true }, { id: 'a', size: null, shown: true }])), 'c a d b', 'A NEW TILE COMES IN AFTER THE ONE THE STANDARD PUTS BEFORE IT');
  assert.equal(view(arrange(['a', 'c', 'd'], P({ standard: [{ id: 'a' }, { id: 'd' }, { id: 'c' }] }), [{ id: 'a', size: null, shown: true }, { id: 'c', size: null, shown: true }])), 'a d c', 'A NEW TILE COMES IN AFTER its standard neighbour, not at the end');
  assert.equal(view(arrange(['a', 'b'], P(), null)), 'a b', 'nothing kept: the standard');
  assert.equal(view(arrange(['a', 'b'], P(), [{ id: 'b', size: null, shown: true }, { id: 'b', size: 'large', shown: true }])), 'a b', 'a tile named twice counts once');
});

test('DASHBOARD: what is kept round-trips, and anything else is no layout', () => {
  const t: Tile[] = [
    { id: 'c', size: 'small', shown: true },
    { id: 'a', size: null, shown: false },
  ];
  assert.equal(encodeLayout(t), '[["c","s",1],["a","",0]]');
  assert.deepEqual(decodeLayout(encodeLayout(t)), t);
  for (const bad of ['', 'x', '{}', '[1]', '[[2,"s",1]]']) assert.equal(decodeLayout(bad), null, JSON.stringify(bad));
  assert.equal(dashboardKey('page.dash', 'tiles'), 'dashboard.page.dash.tiles', 'ONE KEY PER PAGE AND GRID, in the kept keys alphabet');
  assert.equal(dashboardKey('Page.Dash', 'My Tiles'), 'dashboard.page.dash.my_tiles');
});

test('DASHBOARD: moves stay in the list; a drop takes the other tile place', () => {
  const t = standardLayout(['a', 'b', 'c'], P());
  assert.equal(view(shiftTile(t, 'b', -1)), 'b a c');
  assert.equal(view(shiftTile(t, 'a', -1)), 'a b c', 'the first cannot go earlier');
  assert.equal(view(shiftTile(t, 'c', 1)), 'a b c', 'the last cannot go later');
  assert.equal(view(dropTile(t, 'a', 'c')), 'b c a');
  assert.equal(view(dropTile(t, 'c', 'a')), 'c a b');
});

test('DASHBOARD: the layout is one of the preferences the platform keeps', () => {
  const reg = parse(readFileSync(new URL('../../../../packs/core/config-registry.yaml', import.meta.url), 'utf8'));
  const keys: any[] = reg.keys;
  const kept = keys.find((k: any) => k?.key === 'prefs.kept');
  assert.ok(kept?.default?.includes('dashboard'), 'THE DASHBOARD LAYOUT IS A KEPT PREFERENCE');
  assert.ok(dashboardKey('page.dash', 'tiles')!.startsWith(`${'dashboard'}.`), 'its key is that kept name and a suffix');
});

test('DASHBOARD: its texts reach the document, in the reader language', () => {
  const { bundle, errors } = built();
  assert.deepEqual(errors, []);
  const strings = (locale: string) => (compileScreen(bundle, { roles: ['coordinator'], size: 'expanded', client: clientOf('web-1'), locale, route: 'page.dash' }).doc as ScreenDoc).strings;
  assert.equal(strings('fr')['dashboard.customise'], 'Personnaliser', 'THE DASHBOARD TEXTS SHIP IN THE READER LANGUAGE');
  assert.equal(strings('en')['dashboard.reset'], 'Back to the standard');
});

test('DASHBOARD: a kept size is one of the three, nothing inherited', () => {
  for (const code of ['toString', 'constructor', '__proto__']) assert.equal(decodeLayout(JSON.stringify([['a', code, 1]]))?.[0].size, null, `A SIZE CODE IS ONE OF THE THREE: ${code}`);
});

test('DASHBOARD: a move steps over the tiles that do not show (hidden, or not on this size)', () => {
  const t: Tile[] = ['a', 'b', 'c'].map((id) => ({ id, size: null, shown: id !== 'b' }));
  assert.equal(view(shiftTile(t, 'c', -1)), 'c a b-', 'MOVE EARLIER STEPS OVER A HIDDEN TILE');
  assert.equal(view(shiftTile(t, 'a', 1)), 'b- c a', 'MOVE LATER STEPS OVER A HIDDEN TILE');
  const shows = (x: Tile) => x.shown && x.id !== 'a';
  assert.equal(view(shiftTile(t, 'c', -1, shows)), 'a b- c', 'nothing shown before it: it stays');
});

test('DASHBOARD: what the document does not hold is kept on Save, where it was', () => {
  const kept: Tile[] = [{ id: 'x', size: 'large', shown: true }, { id: 'a', size: null, shown: true }, { id: 'y', size: null, shown: false }, { id: 'b', size: null, shown: true }];
  const draft: Tile[] = [{ id: 'b', size: 'small', shown: true }, { id: 'a', size: null, shown: true }];
  assert.equal(view(keepOthers(draft, kept)), 'x:l b:s a y-', 'KEEP OTHERS: A TILE THIS SIZE DOES NOT HOLD STAYS KEPT');
  assert.equal(view(keepOthers(draft, null)), 'b:s a');
  assert.equal(view(keepOthers(draft, [...kept, kept[0]])), 'x:l b:s a y-', 'one entry per tile');
});

test('an arrangement not saved, or a save on its way, holds popups back on web and native (ADR 036)', () => {
  for (const f of ['web/src/dashboard.tsx', 'native/src/dashboard.tsx']) {
    const src = readFileSync(new URL(`../../${f}`, import.meta.url), 'utf8');
    assert.match(src, /useHoldPopups\(g\.changed \|\| g\.saving\)/, `DASHBOARD: AN ARRANGEMENT NOT SAVED HOLDS POPUPS (${f})`);
  }
});
