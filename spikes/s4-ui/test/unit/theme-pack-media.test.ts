// G-PCB-12: a tenant whose theme comes from another pack (`theme_pack`) ships that pack's media too, so an `asset:`
// address resolves for files of either pack. The blueprint pack's media are copied first, then the theme pack's,
// under the same copy rules (G-PCB-9: asset paths of a media type, plain files inside the pack's media folder). Neither
// pack wins on a path both ship: the build stops and names both, never overwrites.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { parse, stringify } from 'yaml';
import { DEFAULT_PACK_ROOTS, FIXTURES, loadTenant, mediaPacks } from '@s4/compiler';

const SPIKE = join(import.meta.dirname, '..', '..');
const TENANT = 'oakridge-tutoring';
const put = (p: string, body: string) => {
  mkdirSync(dirname(p), { recursive: true });
  writeFileSync(p, body);
};

test('G-PCB-12 MEDIA PACKS: the blueprint pack, then the theme pack when it is another one, each once', () => {
  assert.deepEqual(mediaPacks({ pack: { id: 'a', root: '/r' }, themePack: null }), [{ id: 'a', root: '/r' }], 'BLUEPRINT PACK ALONE');
  assert.deepEqual(mediaPacks({ pack: { id: 'a', root: '/r' }, themePack: { id: 'b', root: '/x' } }), [{ id: 'a', root: '/r' }, { id: 'b', root: '/x' }], 'THEME PACK MEDIA COPIED AFTER THE BLUEPRINT PACK');
  assert.deepEqual(mediaPacks({ pack: { id: 'a', root: '/r' }, themePack: { id: 'a', root: '/r' } }), [{ id: 'a', root: '/r' }], 'ONE PACK ONCE');
  assert.deepEqual(mediaPacks({ pack: { id: 'a' }, themePack: { id: 'b', root: '/x' } }), [{ id: 'b', root: '/x' }], 'A PACK NOT FOUND HAS NO MEDIA');
  assert.deepEqual(mediaPacks({ pack: null }), []);
});

/** A scratch world: the fixture tenant on a copy of the tutoring pack (`tutoring-media`) with its theme from `brand`. */
function world(t2: { after(f: () => void): void }, themePack: string | undefined = 'brand') {
  const tmp = mkdtempSync(join(tmpdir(), 's4-theme-media-'));
  const roots = join(tmp, 'packs');
  cpSync(join(SPIKE, '..', '..', 'packs', 'tutoring'), join(roots, 'tutoring-media'), { recursive: true });
  put(join(roots, 'brand', 'ui', 'theme.yaml'), stringify({ format: 'theme/1', set: { 'color.brand.primary': '#123456' } }));
  const tenants = join(tmp, 'tenants');
  cpSync(join(FIXTURES, 'tenants', TENANT), join(tenants, TENANT), { recursive: true });
  const yaml = join(tenants, TENANT, 'tenant.yaml');
  const t = { ...parse(readFileSync(yaml, 'utf8')), pack: 'tutoring-media' };
  put(yaml, stringify(themePack === undefined ? t : { ...t, theme_pack: themePack }));
  const out = join(SPIKE, 'out', `test-theme-media-${process.pid}-${Math.random().toString(36).slice(2)}`);
  t2.after(() => {
    rmSync(tmp, { recursive: true, force: true });
    rmSync(out, { recursive: true, force: true });
  });
  const build = () => spawnSync('npx', ['tsx', 'compiler/src/cli.ts', '--product', '--tenants', tenants, '--pack-root', roots, '--tenant', TENANT, '--out', out], { cwd: SPIKE, encoding: 'utf8' });
  return { roots, tenants, out, build };
}

test('G-PCB-12 LOAD: a theme_pack other than the blueprint pack is returned with its root; none without one', (t2) => {
  const w = world(t2);
  const f = loadTenant(TENANT, join(w.tenants, TENANT), [...DEFAULT_PACK_ROOTS, w.roots]);
  assert.deepEqual(f.themePack, { id: 'brand', root: w.roots }, 'THE THEME PACK AND ITS ROOT');
  assert.equal(loadTenant(TENANT).themePack, null, 'NO THEME PACK NAMED');
});

test('G-PCB-12 BUILD: the theme pack media ship beside the blueprint pack ones', (t2) => {
  const w = world(t2);
  put(join(w.roots, 'tutoring-media', 'media', 'backgrounds', 'sky_1.png'), 'blueprint');
  put(join(w.roots, 'brand', 'media', 'galleries', 'hero_1.webp'), 'theme');
  const ok = w.build();
  assert.equal(ok.status, 0, ok.stderr);
  assert.equal(readFileSync(join(w.out, 'assets', 'backgrounds', 'sky_1.png'), 'utf8'), 'blueprint');
  assert.ok(existsSync(join(w.out, 'assets', 'galleries', 'hero_1.webp')), 'THE THEME PACK MEDIA SHIP');
  assert.equal(readFileSync(join(w.out, 'assets', 'galleries', 'hero_1.webp'), 'utf8'), 'theme');
});

test('G-PCB-12 BUILD: a path both packs ship stops the build, and the theme pack file follows the same copy rules', (t2) => {
  const w = world(t2);
  put(join(w.roots, 'tutoring-media', 'media', 'sky.png'), 'blueprint');
  put(join(w.roots, 'brand', 'media', 'sky.png'), 'theme');
  const both = w.build();
  assert.equal(both.status, 2, 'A PATH BOTH PACKS SHIP STOPS THE BUILD');
  assert.match(both.stderr, /pack brand media refused: sky\.png: also shipped by pack tutoring-media/);
  rmSync(join(w.roots, 'brand', 'media', 'sky.png'));
  put(join(w.roots, 'brand', 'media', 'run.js'), 'alert(1)');
  const bad = w.build();
  assert.equal(bad.status, 2, 'THE THEME PACK MEDIA FOLLOW THE COPY RULES');
  assert.match(bad.stderr, /pack brand media refused: run\.js: not an asset path of a media type/);
});
