// ds-phone-feel: on a device the look's font is a file in the app's binary (native/app.json, the expo-font plugin).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import { compileTheme } from '@s4/compiler';
import { core } from './helpers';
import { createElement as h } from 'react';
import { html, recordsCtx } from './native-render.ts';
const { familyFor, SHIPPED, ThemeCtx } = await import('../../native/src/text.tsx');
const { Platform } = await import('react-native');
const { nativeRegistry, Txt } = await import('../../native/src/registry.tsx');

const at = (p: string) => new URL(`../../${p}`, import.meta.url);
const theme = (t: object) => compileTheme(core.tokens, core.resolver, t as any, 'light', 'comfortable') as Record<string, string>;
const sources = [...readdirSync(at('native/src'), { recursive: true }).map((f) => `native/src/${f}`), ...readdirSync(at('web/src/blocks')).map((d) => `web/src/blocks/${d}/native.tsx`)]
  .filter((f) => /\.tsx?$/.test(f) && !f.includes('/generated/'))
  .flatMap((f) => { try { return [[f, readFileSync(at(f), 'utf8')] as const]; } catch { return []; } });

test('a device draws the first font of the list that the app ships, else its own', () => {
  const modern = theme({ look: 'modern', brand: { color: '#b4441f' } })['font.family.body'];
  for (const os of ['ios', 'android']) {
    assert.equal(familyFor(modern, os), 'Schibsted Grotesk', 'THE LOOK\'S FONT ON A DEVICE');
    assert.equal(familyFor(`"Brand Sans", ${modern}`, os), 'Schibsted Grotesk', 'a brand font has no file in the app: the look\'s own');
    assert.equal(familyFor(theme({})['font.family.body'], os), undefined, 'classic: the device\'s own font');
  }
  assert.equal(familyFor(modern, 'web'), modern, 'a browser takes the whole list');
});

test('the app ships a file for every weight the looks and the blocks ask for, on both systems', () => {
  const plugin = JSON.parse(readFileSync(at('native/app.json'), 'utf8')).expo.plugins.find((p: any) => p[0] === 'expo-font')[1];
  const [family] = plugin.android.fonts;
  assert.deepEqual([family.fontFamily], SHIPPED);
  const files = family.fontDefinitions.map((d: any) => d.path);
  assert.deepEqual(plugin.ios.fonts, files);
  const register = readFileSync(at('../../docs/licences.md'), 'utf8');
  for (const f of files) {
    const bytes = readFileSync(at(`native/${f}`));
    assert.equal(bytes.readUInt32BE(0), 0x00010000, `${f} is a TrueType font`);
    assert.ok(register.includes(createHash('sha256').update(bytes).digest('hex')), `A FONT WITHOUT ITS ROW IN THE LICENCE REGISTER: ${f}`);
  }
  const has = new Set(family.fontDefinitions.map((d: any) => d.weight));
  const asked = new Set([
    ...Object.entries(theme({ look: 'modern', brand: { color: '#b4441f' } })).filter(([k]) => /weight/i.test(k)).map(([, v]) => +v),
    ...sources.flatMap(([, s]) => [...s.matchAll(/fontWeight: '(\d+)'/g)].map((m) => +m[1])),
  ]);
  assert.deepEqual([...asked].filter((w) => !has.has(w)), [], 'NO FILE FOR THIS WEIGHT');
});

test('a text or an input comes from native/src/text.tsx, which gives it the font', () => {
  const direct = sources.filter(([f, s]) => f !== 'native/src/text.tsx' && /import \{[^}]*\bText(Input)?\b[^}]*\} from 'react-native'/.test(s)).map(([f]) => f);
  assert.deepEqual(direct, [], 'TEXT WITHOUT THE LOOK\'S FONT');
});

test('drawn on a device, a text asks for the shipped font by its name, never for the theme\'s whole list', () => {
  const t = theme({ look: 'modern', brand: { color: '#b4441f' } });
  const was = Platform.OS;
  try {
    for (const os of ['ios', 'android']) {
      (Platform as any).OS = os;
      const Region = nativeRegistry([]).primitives.region as any;
      const node = { type: 'region', id: 'd', label: 'Panel', drawer: { open_on: 'open', close: { kind: 'route', route: 'page.a', args: {} } }, children: [] };
      const drawn = html(h(ThemeCtx.Provider, { value: t }, h(Txt, null, 'Words'), h(Region, { node: { ...node, drawer: undefined }, ctx: recordsCtx({ theme: t }) })));
      const asked = [...drawn.matchAll(/font-family:([^;"]*)/g)].map((m) => m[1].replace(/&[^;]+;/g, ''));
      assert.ok(asked.length > 0, 'a font is asked for');
      assert.deepEqual([...new Set(asked)], ['Schibsted Grotesk'], `A LIST OF FONTS GIVEN TO A DEVICE: ${os}`);
    }
  } finally {
    (Platform as any).OS = was;
  }
});

test('wherever the app reads a font from the theme it takes the device\'s name for it; both ways into the app link the font sheet', () => {
  const app = sources.filter(([f]) => !f.startsWith('native/src/theme/'));
  const reads = app.flatMap(([f, s]) => s.split('\n').filter((l) => /\['(font\.family|tile\.value\.family)/.test(l) && !/^\s*(\/\/|\*|\/\*)/.test(l)).map((l) => [f, l] as const));
  assert.ok(reads.length >= 5);
  assert.deepEqual(reads.filter(([, l]) => (l.match(/(?<!\?\? )\w+\['(font\.family|tile\.value\.family)|useContext\(ThemeCtx\)\['font/g) ?? []).length > (l.match(/familyFor\(/g) ?? []).length).map(([f, l]) => `${f}: ${l.trim().slice(0, 80)}`), [], 'A FONT READ PAST familyFor');
  for (const f of ['native/src/NativeApp.tsx', 'native/src/shell/Shell.tsx'])
    assert.match(sources.find(([n]) => n === f)![1], /^ {2}useBrandFonts\(/m, `THE FONT SHEET IS LINKED: ${f}`);
});
