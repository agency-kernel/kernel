// Icon sets (lane KV): a tenant theme's `icons.set` picks a second, outline set besides the default one; the names stay
// the registry's, a name the set lacks draws from the default set, an unknown set is the default, and every icon a
// block draws goes through the registry. Only shipped MIT/ISC shapes, each set recorded in the licence register.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { ICON_SHAPES, iconShape } from '@s4/runtime';
import { DEFAULT_ICON_SET, ICON_SET_NAMES, ICON_SETS, iconSetOf, resolveIcon } from '../../runtime/src/registry/icon-sets.ts';
import { OUTLINE_SHAPES } from '../../runtime/src/registry/icon-outline.ts';
import { compileTheme, validateTheme } from '../../compiler/src/tokens.ts';
import { core } from './helpers.ts';

const ROOT = new URL('../..', import.meta.url).pathname;
const REGISTRY = Object.keys(ICON_SHAPES);

test('the sets: default (the registry shapes, drawn as before) and outline', () => {
  assert.deepEqual([...ICON_SET_NAMES].sort(), ['default', 'outline']);
  assert.equal(ICON_SETS.default.shapes, ICON_SHAPES);
  // the default root is what every icon drew before sets: a theme without `icons.set` renders the same
  assert.equal(ICON_SETS.default.viewBox, '0 0 24 24');
  assert.deepEqual(ICON_SETS.default.root, { fill: 'none', stroke: 'currentColor', strokeWidth: 2, strokeLinecap: 'round', strokeLinejoin: 'round' });
  assert.equal(ICON_SETS.outline.viewBox, '0 0 512 512');
});

test('a set only redraws registry names; a name it lacks falls back to the default shape', () => {
  const extra = Object.keys(OUTLINE_SHAPES).filter((n) => !iconShape(n));
  assert.deepEqual(extra, [], 'the outline set names only registry icons');
  for (const n of REGISTRY) {
    const r = resolveIcon(n, 'outline');
    assert.ok(r, n);
    if (Object.hasOwn(ICON_SETS.outline.shapes, n)) assert.equal(r.set, 'outline', n);
    else assert.deepEqual([r.set, r.shape], ['default', iconShape(n)], `${n} falls back to the default set`);
  }
  // the names without a faithful outline drawing today
  assert.deepEqual(REGISTRY.filter((n) => !Object.hasOwn(ICON_SETS.outline.shapes, n)).sort(), ['door', 'handshake', 'mars', 'user-check', 'user-cog', 'user-search', 'user-x', 'venus']);
  assert.equal(resolveIcon('gear', 'outline')?.shape, resolveIcon('settings', 'outline')?.shape, 'gear stays an alias of settings');
  assert.ok(Object.keys(OUTLINE_SHAPES).length >= 50);
});

test('an unknown name draws nothing in every set; an unknown or absent set is the default', () => {
  for (const set of [...ICON_SET_NAMES, undefined, 'nope'])
    for (const n of ['nope', '__proto__', 'constructor', 'toString', '', undefined, 3]) assert.equal(resolveIcon(n, set), null, `${String(n)} is no icon in set ${String(set)}`);
  for (const s of [undefined, null, '', 'nope', '__proto__', 'toString', 42]) assert.equal(iconSetOf(s), DEFAULT_ICON_SET, `${String(s)} is not a set`);
  assert.equal(resolveIcon('calendar', 'nope')?.set, 'default');
  assert.equal(resolveIcon('calendar', undefined)?.shape, ICON_SHAPES.calendar);
  assert.equal(resolveIcon('calendar', 'outline')?.set, 'outline');
});

test('outline shapes are plain SVG elements: no external reference, no script, no style', () => {
  const tags = new Set(['path', 'circle', 'rect', 'line', 'polyline', 'polygon', 'ellipse']);
  for (const [n, shape] of Object.entries(OUTLINE_SHAPES))
    for (const [tag, attrs] of shape) {
      assert.ok(tags.has(tag), `${n}: ${tag}`);
      for (const [k, v] of Object.entries(attrs)) {
        assert.ok(!/^on|^style$|href/i.test(k), `${n}: attribute ${k}`);
        assert.ok(!/url\(|javascript:|</i.test(v), `${n}: ${k}=${v}`);
      }
    }
});

test('each set keeps its licence notice and is recorded in the licence register', () => {
  const register = readFileSync(join(ROOT, '../../docs/licences.md'), 'utf8');
  const sets = [
    { file: 'runtime/src/registry/icons.ts', notice: 'ISC License', licence: 'ISC' },
    { file: 'runtime/src/registry/icon-outline.ts', notice: 'Copyright (c) 2015-present Ionic', licence: 'MIT' },
  ];
  for (const s of sets) {
    const head = readFileSync(join(ROOT, s.file), 'utf8').slice(0, 4000);
    assert.ok(head.includes(s.notice), `${s.file} keeps its licence notice`);
    assert.ok(new RegExp(`\\| ${s.licence} \\| \`spikes/s4-ui/${s.file.replace(/[.]/g, '\\.')}\``).test(register), `${s.file} is recorded in docs/licences.md`);
  }
});

test('every icon a block draws goes through the registry (no SVG or shape outside icons/)', () => {
  const files: string[] = [];
  const walk = (d: string) => {
    for (const e of readdirSync(d)) {
      const p = join(d, e);
      if (e === 'node_modules') continue;
      if (statSync(p).isDirectory()) walk(p);
      // a test reads the registry to check it (native's theme.test.ts compares its Lucide names with ICON_SHAPES); it draws nothing
      else if (/\.(tsx?|jsx?)$/.test(e) && !/\.test\.(tsx?|jsx?)$/.test(e)) files.push(p);
    }
  };
  walk(join(ROOT, 'web/src'));
  walk(join(ROOT, 'native/src'));
  // a chart draws data, not icons, and the call's whiteboard draws people's strokes (row k-call-whiteboard): each may
  // own an <svg>, never an icon shape
  const DATA_GRAPHICS = ['/web/src/blocks/chart/', '/web/src/blocks/video-call/board-view.tsx'];
  const outside = files.filter((f) => {
    if (f.includes('/web/src/icons/')) return false;
    const src = readFileSync(f, 'utf8');
    return /\biconShape\(|\bICON_SHAPES\b|OUTLINE_SHAPES/.test(src) || (/<svg\b/.test(src) && !DATA_GRAPHICS.some((d) => f.includes(d)));
  });
  assert.deepEqual(outside.map((f) => f.slice(ROOT.length)), [], 'draw icons with <Icon name> (web/src/icons)');
});

test('icons.set is a core token: a pack or tenant theme carrying it compiles to it; absent, the default', () => {
  const theme = (overlay: any, pack?: any) => compileTheme(core.tokens, core.resolver, overlay, 'light', 'comfortable', pack);
  assert.equal(theme({ set: {} })['icons.set'], 'default', 'a theme without icons.set draws the default set');
  assert.equal(theme({ set: { 'icons.set': 'outline' } })['icons.set'], 'outline', 'a tenant overlay picks the outline set');
  assert.equal(theme({ set: {} }, { set: { 'icons.set': 'outline' } })['icons.set'], 'outline', 'a pack theme picks the outline set');
  assert.equal(theme({ set: { 'icons.set': 'default' } }, { set: { 'icons.set': 'outline' } })['icons.set'], 'default', 'the tenant overlay wins over the pack');
});

test('a theme naming an icon set the registry lacks is refused', () => {
  const codes = (overlay: any, pack?: any) => validateTheme(core.tokens, core.resolver, overlay, pack).map((e) => `${e.code}:${e.params.set ?? e.params.token}:${e.params.source}`);
  assert.deepEqual(codes({ set: { 'icons.set': 'outline' } }, { set: { 'icons.set': 'default' } }), [], 'known sets pass');
  assert.ok(codes({ set: { 'icons.set': 'sparkly' } }).includes('ui.theme.unknown_icon_set:sparkly:tenant'), 'an unknown set from a tenant');
  assert.ok(codes({ set: {} }, { set: { 'icons.set': 'toString' } }).includes('ui.theme.unknown_icon_set:toString:pack'), 'an unknown set from a pack');
  assert.ok(codes({ set: {} }, { set: {}, schemes: { dark: { 'icons.set': 7 } } }).includes('ui.theme.unknown_icon_set:7:pack:dark'), 'not a set name');
  assert.ok(codes({ set: {}, schemes: { dark: { 'icons.set': 'sparkly' } } }).includes('ui.theme.unknown_icon_set:sparkly:tenant:dark'), 'an unknown set in a tenant scheme');
});
