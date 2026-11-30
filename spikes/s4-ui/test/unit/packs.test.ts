// Pack resolution (UI conception, F0-b item 6): a tenant's pack is read from pack roots (the kernel's `packs/` or an
// external directory), path-checked so nothing outside a root is read; a tenant's navigation and screens may be the
// pack's base patched by stable id (set, add from offered, hide, order).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cpSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { stringify } from 'yaml';
import { buildBundle, DEFAULT_PACK_ROOTS, FIXTURES, findPack, loadTenant, packFile, PackResolveError, patchNavigation, patchScreens, validateBundle } from '@s4/compiler';
import type { ReasonCode } from '@s4/schema';
import { core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const item = (id: string, icon = 'calendar', route = `page.${id}`) => ({ id, label: { t: `nav.${id}` }, icon, route });
const BASE_NAV = {
  format: 'ui/1',
  id: 'nav.main',
  pattern: { compact: 'bottom-tabs', medium: 'rail', expanded: 'sidebar' },
  items: [item('sessions'), item('reports', 'receipt'), item('learners', 'users')],
  offered: [item('calendar'), item('settings', 'settings')],
};
const BASE_ROUTES = { format: 'ui/1', home: 'page.learners', routes: {}, offered: {} };

function write(p: string, v: unknown) {
  mkdirSync(join(p, '..'), { recursive: true });
  writeFileSync(p, typeof v === 'string' ? v : stringify(v));
}

/** A scratch world: an external pack root with pack `sample`, and a copy of a fixture tenant naming it. */
function world(nav: unknown, screens?: unknown) {
  const tmp = mkdtempSync(join(tmpdir(), 's4-packs-'));
  const root = join(tmp, 'external-packs');
  write(join(root, 'sample', 'ui', 'theme.yaml'), { format: 'theme/1', set: { 'color.brand.primary': '#123456' } });
  write(join(root, 'sample', 'ui', 'navigation.yaml'), BASE_NAV);
  write(join(root, 'sample', 'ui', 'routes.yaml'), BASE_ROUTES);
  const tenant = join(tmp, 'tenant');
  cpSync(join(FIXTURES, 'tenants', TENANT), tenant, { recursive: true });
  const t = loadTenant(TENANT).tenant;
  write(join(tenant, 'tenant.yaml'), { ...t, pack: 'sample' });
  write(join(tenant, 'navigation.yaml'), nav);
  if (screens) write(join(tenant, 'screens.yaml'), screens);
  return { tmp, root, tenant, done: () => rmSync(tmp, { recursive: true, force: true }) };
}
const codes = (f: () => unknown) => {
  try {
    f();
  } catch (e) {
    if (e instanceof PackResolveError) return e.reasons.map((r) => r.code);
    throw e;
  }
  return [];
};

test('a pack in an external root loads its theme and base navigation without copying into the kernel', () => {
  const w = world({ format: 'ui/1', base: 'pack', patch: [] });
  try {
    const f = loadTenant(TENANT, w.tenant, [w.root, ...DEFAULT_PACK_ROOTS]);
    assert.deepEqual(f.pack, { id: 'sample', exists: true, root: w.root });
    assert.equal(f.packTheme.set['color.brand.primary'], '#123456');
    assert.deepEqual(f.navigation.items.map((i: any) => i.id), ['sessions', 'reports', 'learners']);
    assert.equal('offered' in f.navigation, false, 'offered items are not navigation');
    // without the external root, the pack is not found and nothing of it is read
    assert.deepEqual(codes(() => loadTenant(TENANT, w.tenant)), ['ui.pack.no_base']);
  } finally {
    w.done();
  }
});

test('the kernel pack still resolves from the default root, and fixture tenants load unchanged', () => {
  assert.ok(findPack('tutoring'));
  assert.ok(loadTenant(TENANT).packTheme, 'the tutoring theme');
  assert.equal(findPack('no-such-pack'), null);
});

test('navigation patch: set, add from offered, hide and order by stable id; the result validates', () => {
  const w = world({
    format: 'ui/1',
    base: 'pack',
    pattern: { compact: 'bottom-tabs', medium: 'sidebar', expanded: 'sidebar' },
    patch: [
      { set: { item: 'learners', icon: 'graduation-cap' } },
      { add: { item: 'settings', after: 'sessions' } },
      { add: { item: 'calendar' } },
      { hide: { item: 'reports' } },
      { order: ['learners', 'calendar'] },
    ],
  });
  try {
    const f = loadTenant(TENANT, w.tenant, [w.root]);
    assert.deepEqual(f.navigation.items.map((i: any) => i.id), ['learners', 'calendar', 'sessions', 'settings']);
    assert.equal(f.navigation.items[0].icon, 'graduation-cap');
    assert.equal(f.navigation.pattern.medium, 'sidebar', 'top-level keys replace the base');
    const { bundle, errors } = buildBundle(core, f);
    assert.deepEqual([...errors, ...validateBundle(bundle)].filter((e) => e.code.startsWith('ui.nav') || e.code.includes('navigation')), []);
  } finally {
    w.done();
  }
});

test('navigation patch refusals: unknown target, not offered, duplicate, forbidden path, unknown op, items with base', () => {
  const run = (patch: unknown[], extra: object = {}) => {
    const errors: ReasonCode[] = [];
    patchNavigation(structuredClone(BASE_NAV), { format: 'ui/1', base: 'pack', patch, ...extra }, errors);
    return errors.map((e) => e.code);
  };
  assert.deepEqual(run([{ set: { item: 'nope', icon: 'x' } }]), ['ui.ref.unknown_patch_target']);
  assert.deepEqual(run([{ hide: { item: 'nope' } }]), ['ui.ref.unknown_patch_target']);
  assert.deepEqual(run([{ order: ['sessions', 'nope'] }]), ['ui.ref.unknown_patch_target']);
  assert.deepEqual(run([{ order: ['reports', 'reports', 'reports'] }]), ['ui.patch.duplicate'], 'a repeated id never copies an item');
  assert.deepEqual(run([{ add: { item: 'billing' } }]), ['ui.patch.not_offered'], 'only what the pack offers');
  assert.deepEqual(run([{ add: { item: 'calendar', after: 'nope' } }]), ['ui.ref.unknown_patch_target']);
  assert.deepEqual(run([{ add: { item: 'calendar' } }, { add: { item: 'calendar' } }]), ['ui.patch.duplicate']);
  assert.deepEqual(run([{ set: { item: 'sessions', id: 'other' } }]), ['ui.patch.forbidden_path'], 'ids are stable');
  assert.deepEqual(run([{ set: { item: 'sessions', '__proto__.polluted': 'yes' } }]), ['ui.patch.forbidden_path']);
  assert.equal(({} as any).polluted, undefined);
  assert.deepEqual(run([{ remove: { item: 'sessions' } }]), ['ui.patch.unknown_op']);
  assert.deepEqual(run([{ set: { item: 'sessions' }, hide: { item: 'reports' } }]), ['ui.patch.unknown_op'], 'one operation per entry');
  assert.deepEqual(run([], { items: [item('x')] }), ['ui.patch.base_and_list']);
  const errors: ReasonCode[] = [];
  const out = patchNavigation(structuredClone(BASE_NAV), { base: 'pack', patch: [{ set: { item: 'sessions', 'label.t': 'nav.other' } }] }, errors);
  assert.equal(out.items[0].label.t, 'nav.other');
  assert.equal(BASE_NAV.items[0].label.t, 'nav.sessions', 'the base is never changed');
});

test('screens patch: set, add from offered and hide by route id; home replaces the base', () => {
  const base = { format: 'ui/1', home: 'page.a', routes: { 'page.a': { variants: [{ page: 'page.a' }] }, 'page.b': { variants: [{ page: 'page.b' }] } }, offered: { 'page.c': { variants: [{ page: 'page.c' }] } } };
  const errors: ReasonCode[] = [];
  const out = patchScreens(base, { base: 'pack', home: 'page.c', patch: [{ add: { route: 'page.c' } }, { hide: { route: 'page.b' } }, { set: { route: 'page.a', variants: [{ page: 'page.c' }] } }] }, errors);
  assert.deepEqual(errors, []);
  assert.deepEqual(out, { format: 'ui/1', home: 'page.c', routes: { 'page.a': { variants: [{ page: 'page.c' }] }, 'page.c': { variants: [{ page: 'page.c' }] } } });
  const bad: ReasonCode[] = [];
  patchScreens(base, { base: 'pack', routes: {}, patch: [{ add: { route: 'page.z' } }, { hide: { route: 'page.z' } }, { order: [] }, { add: { route: '__proto__' } }] }, bad);
  assert.deepEqual(bad.map((e) => e.code), ['ui.patch.base_and_list', 'ui.patch.not_offered', 'ui.ref.unknown_patch_target', 'ui.patch.unknown_op', 'ui.patch.not_offered']);
});

test('a tenant screens file with base: pack loads from the pack routes', () => {
  const w = world({ format: 'ui/1', base: 'pack', patch: [] }, { format: 'ui/1', base: 'pack', home: 'page.sessions', patch: [] });
  try {
    const f = loadTenant(TENANT, w.tenant, [w.root]);
    assert.deepEqual(f.screens, { format: 'ui/1', home: 'page.sessions', routes: {} });
  } finally {
    w.done();
  }
});

test('path checks: a symlink out of the root, a relative root, and names that are not plain are refused', () => {
  const w = world({ format: 'ui/1', base: 'pack', patch: [] });
  try {
    const outside = join(w.tmp, 'outside');
    write(join(outside, 'navigation.yaml'), BASE_NAV);
    write(join(outside, 'pack', 'ui', 'theme.yaml'), { format: 'theme/1', set: {} });
    // a file of the pack that is a symlink to a file outside the root
    rmSync(join(w.root, 'sample', 'ui', 'navigation.yaml'));
    symlinkSync(join(outside, 'navigation.yaml'), join(w.root, 'sample', 'ui', 'navigation.yaml'));
    assert.deepEqual(codes(() => loadTenant(TENANT, w.tenant, [w.root])), ['ui.pack.path_escape']);
    // a whole pack that is a symlink out of the root
    symlinkSync(join(outside, 'pack'), join(w.root, 'linked'));
    assert.deepEqual(codes(() => findPack('linked', [w.root])), ['ui.pack.path_escape']);
    // the ui folder itself linked out
    rmSync(join(w.root, 'sample', 'ui'), { recursive: true });
    symlinkSync(join(outside, 'pack', 'ui'), join(w.root, 'sample', 'ui'));
    assert.deepEqual(codes(() => packFile(w.root, 'sample', 'ui', 'theme.yaml')), ['ui.pack.path_escape']);
    // a symlink that stays inside the root is fine
    write(join(w.root, 'other', 'ui', 'theme.yaml'), { format: 'theme/1', set: {} });
    symlinkSync(join(w.root, 'other'), join(w.root, 'alias'));
    assert.ok(packFile(w.root, 'alias', 'ui', 'theme.yaml'));
    // names that are not plain, and relative roots
    for (const [pack, rel] of [['../outside', []], ['sample', ['..', '..', 'outside']], ['sample', ['ui/../..']], ['sample', ['/etc/passwd']], ['Sample', []], ['sample', ['']]] as const)
      assert.deepEqual(codes(() => packFile(w.root, pack, ...rel)), ['ui.pack.path_escape'], `${pack} ${rel.join('/')}`);
    assert.deepEqual(codes(() => packFile('relative/root', 'sample')), ['ui.pack.path_escape']);
    assert.equal(packFile(w.root, 'sample', 'missing.yaml'), null, 'a missing file is just absent');
  } finally {
    w.done();
  }
});
