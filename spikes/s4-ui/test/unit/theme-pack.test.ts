// A tenant's theme from another pack (G-THEME-22): `theme_pack: <id>` in tenant.yaml takes the base theme from that
// pack instead of the blueprint pack, found in the build's pack roots (the compile CLI and build:app take
// `--pack-root <dir>`) through the same path guard; absent, the blueprint pack's theme as before.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { parse, stringify } from 'yaml';
import { buildBundle, compileTheme, DEFAULT_PACK_ROOTS, FIXTURES, listTenants, loadTenant, PACKS, PackResolveError, validateBundle } from '@s4/compiler';
import { Tenant } from '@s4/schema';
import { core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const TENANT = 'oakridge-tutoring';
const BRAND = '#123456';

function write(p: string, v: unknown) {
  mkdirSync(join(p, '..'), { recursive: true });
  writeFileSync(p, typeof v === 'string' ? v : stringify(v));
}

/** A scratch world: an external pack root holding a theme-only pack `brand`, and a copy of a fixture tenant. */
function world(themePack?: unknown) {
  const tmp = mkdtempSync(join(tmpdir(), 's4-theme-pack-'));
  const root = join(tmp, 'external-packs');
  write(join(root, 'brand', 'ui', 'theme.yaml'), { format: 'theme/1', set: { 'color.brand.primary': BRAND } });
  const tenants = join(tmp, 'tenants');
  const tenant = join(tenants, TENANT);
  cpSync(join(FIXTURES, 'tenants', TENANT), tenant, { recursive: true });
  const t = parse(readFileSync(join(tenant, 'tenant.yaml'), 'utf8'));
  write(join(tenant, 'tenant.yaml'), themePack === undefined ? t : { ...t, theme_pack: themePack });
  return { tmp, root, tenants, tenant, done: () => rmSync(tmp, { recursive: true, force: true }) };
}
const reasons = (f: () => unknown) => {
  try {
    f();
  } catch (e) {
    if (e instanceof PackResolveError) return e.reasons.map((r) => `${r.code}:${r.params.pack}:${r.params.key ?? ''}`);
    throw e;
  }
  return [];
};

test('theme_pack takes the theme from another pack in an external root; blueprints and navigation stay with pack', () => {
  const w = world('brand');
  try {
    const f = loadTenant(TENANT, w.tenant, [...DEFAULT_PACK_ROOTS, w.root]);
    const plain = loadTenant(TENANT);
    assert.deepEqual(f.packTheme, { format: 'theme/1', set: { 'color.brand.primary': BRAND } });
    assert.deepEqual(f.pack, plain.pack, 'the blueprint pack is unchanged');
    assert.deepEqual(f.navigation, plain.navigation);
    assert.deepEqual(f.screens, plain.screens);
    assert.equal(compileTheme(core.tokens, core.resolver, f.theme, 'light', 'comfortable', f.packTheme)['color.brand.primary'], BRAND);
    const { bundle, errors } = buildBundle(core, f);
    assert.deepEqual([...errors, ...validateBundle(bundle)], []);
  } finally {
    w.done();
  }
});

test('an unknown theme_pack is refused, also when the root holding it is not given', () => {
  const w = world('nope');
  try {
    assert.deepEqual(reasons(() => loadTenant(TENANT, w.tenant, [...DEFAULT_PACK_ROOTS, w.root])), ['ui.pack.unknown:nope:theme_pack']);
  } finally {
    w.done();
  }
  const v = world('brand');
  try {
    assert.deepEqual(reasons(() => loadTenant(TENANT, v.tenant)), ['ui.pack.unknown:brand:theme_pack'], 'not in the default roots');
  } finally {
    v.done();
  }
});

test('a theme_pack that is not a plain name or that leaves its root is refused (path guard)', () => {
  for (const bad of ['../outside', 'brand/ui', '/etc', 'Brand', '', 5]) {
    const w = world(bad);
    try {
      assert.deepEqual(reasons(() => loadTenant(TENANT, w.tenant, [...DEFAULT_PACK_ROOTS, w.root])).map((r) => r.split(':')[0]), ['ui.pack.path_escape'], String(bad));
    } finally {
      w.done();
    }
    assert.equal(Tenant.safeParse({ ...loadTenant(TENANT).tenant, theme_pack: bad }).success, false, `schema refuses ${bad}`);
  }
  // a theme pack that is a symlink out of its root
  const w = world('linked');
  try {
    write(join(w.tmp, 'outside', 'ui', 'theme.yaml'), { format: 'theme/1', set: {} });
    symlinkSync(join(w.tmp, 'outside'), join(w.root, 'linked'));
    assert.deepEqual(reasons(() => loadTenant(TENANT, w.tenant, [...DEFAULT_PACK_ROOTS, w.root])).map((r) => r.split(':')[0]), ['ui.pack.path_escape']);
  } finally {
    w.done();
  }
});

test('a theme_pack naming a pack without ui/theme.yaml is refused, never a fall back to the core defaults', () => {
  const w = world('bare');
  try {
    write(join(w.root, 'bare', 'ui', 'navigation.yaml'), { format: 'navigation/1' });
    assert.deepEqual(reasons(() => loadTenant(TENANT, w.tenant, [...DEFAULT_PACK_ROOTS, w.root])), ['ui.pack.no_theme:bare:theme_pack']);
  } finally {
    w.done();
  }
  const v = world('empty');
  try {
    mkdirSync(join(v.root, 'empty'), { recursive: true });
    assert.deepEqual(reasons(() => loadTenant(TENANT, v.tenant, [...DEFAULT_PACK_ROOTS, v.root])), ['ui.pack.no_theme:empty:theme_pack'], 'no ui/ at all');
  } finally {
    v.done();
  }
});

test('the theme file is read through the path guard: a real pack whose ui/ or ui/theme.yaml is a symlink out of its root is refused', () => {
  // ui/ symlinked out of the root
  const w = world('brand');
  try {
    rmSync(join(w.root, 'brand', 'ui'), { recursive: true });
    write(join(w.tmp, 'outside', 'theme.yaml'), { format: 'theme/1', set: { 'color.brand.primary': '#654321' } });
    symlinkSync(join(w.tmp, 'outside'), join(w.root, 'brand', 'ui'));
    assert.deepEqual(reasons(() => loadTenant(TENANT, w.tenant, [...DEFAULT_PACK_ROOTS, w.root])).map((r) => r.split(':')[0]), ['ui.pack.path_escape'], 'ui/ symlink');
  } finally {
    w.done();
  }
  // ui/theme.yaml symlinked out of the root
  const v = world('brand');
  try {
    rmSync(join(v.root, 'brand', 'ui', 'theme.yaml'));
    write(join(v.tmp, 'outside.yaml'), { format: 'theme/1', set: { 'color.brand.primary': '#654321' } });
    symlinkSync(join(v.tmp, 'outside.yaml'), join(v.root, 'brand', 'ui', 'theme.yaml'));
    assert.deepEqual(reasons(() => loadTenant(TENANT, v.tenant, [...DEFAULT_PACK_ROOTS, v.root])).map((r) => r.split(':')[0]), ['ui.pack.path_escape'], 'theme.yaml symlink');
  } finally {
    v.done();
  }
});

test('a theme pack\'s schema issues are labelled with the theme pack, not the blueprint pack', () => {
  const w = world('brand');
  try {
    write(join(w.root, 'brand', 'ui', 'theme.yaml'), { format: 'theme/9', set: {} });
    const f = loadTenant(TENANT, w.tenant, [...DEFAULT_PACK_ROOTS, w.root]);
    assert.equal(f.packThemeId, 'brand');
    const { bundle } = buildBundle(core, f);
    const files = validateBundle(bundle).filter((r) => r.code === 'ui.schema.invalid').map((r) => r.params.file);
    assert.deepEqual([...new Set(files)], ['packs/brand/ui/theme.yaml']);
  } finally {
    w.done();
  }
  const plain = loadTenant(TENANT);
  assert.equal(plain.packThemeId, plain.packTheme ? plain.pack?.id : null, 'without theme_pack: the blueprint pack');
});

test('default unchanged: without theme_pack every fixture tenant takes its blueprint pack\'s theme', () => {
  for (const name of listTenants()) {
    const f = loadTenant(name);
    assert.equal(Object.hasOwn(f.tenant, 'theme_pack'), false, `${name} names no theme_pack`);
    const file = f.pack ? join(PACKS, f.pack.id, 'ui', 'theme.yaml') : null;
    assert.deepEqual(f.packTheme, file && existsSync(file) ? parse(readFileSync(file, 'utf8')) : null, name);
  }
  const w = world();
  try {
    assert.deepEqual(loadTenant(TENANT, w.tenant, [...DEFAULT_PACK_ROOTS, w.root]).packTheme, loadTenant(TENANT).packTheme, 'an extra root changes nothing without theme_pack');
  } finally {
    w.done();
  }
});

test('the compile CLI takes --pack-root: a tenant\'s theme_pack there reaches its compiled theme', () => {
  const w = world('brand');
  const out = join(SPIKE, 'out', `test-theme-pack-${process.pid}`);
  try {
    const run = (...extra: string[]) => spawnSync('npx', ['tsx', 'compiler/src/cli.ts', '--tenants', w.tenants, '--tenant', TENANT, '--out', out, ...extra], { cwd: SPIKE, encoding: 'utf8' });
    const ok = run('--pack-root', w.root);
    assert.equal(ok.status, 0, ok.stderr);
    const theme = JSON.parse(readFileSync(join(out, 'theme', TENANT, 'light-comfortable.json'), 'utf8'));
    assert.equal(theme['color.brand.primary'], BRAND);
    // without the root the build stops on the unknown theme pack
    const missing = run();
    assert.notEqual(missing.status, 0);
    assert.match(missing.stderr, /ui\.pack\.unknown/);
    const noDir = run('--pack-root', join(w.tmp, 'nowhere'));
    assert.match(noDir.stderr, /--pack-root: no directory/);
  } finally {
    rmSync(out, { recursive: true, force: true });
    w.done();
  }
});
