// Gap 4: modules switched on per tenant through config. Two tenants with the same pages, navigation and roles,
// one with a module on and one with it off: the compiled documents differ (routes, navigation, queries, commands,
// blocks), with no code. The module catalogue comes from the pack's module manifests, as the kernel reads them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SIZE_CLASSES } from '@s4/schema';
import { compileScreen, type Bundle } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const REF_KEYS = new Set(['command', 'query', 'source', 'route', 'plugin']);
/** Every reference in a document, by key (the security test's walk). */
function refsOf(doc: any): { kind: string; id: string }[] {
  const out: { kind: string; id: string }[] = [];
  const visit = (v: any) => {
    if (Array.isArray(v)) v.forEach(visit);
    else if (v && typeof v === 'object')
      for (const [k, x] of Object.entries(v)) {
        if (typeof x === 'string' && REF_KEYS.has(k)) out.push({ kind: k, id: x });
        else visit(x);
      }
  };
  [doc.root, doc.nav, doc.data].forEach(visit);
  return out;
}

const TENANT = 'oakridge-tutoring';
const client = core.clients.find((c) => c.id === 'web-1')!;

/** Every document of the bundle for its first role set: route → (refs, nav routes, block ids). */
function compileAll(b: Bundle, opts = {}, roles = b.files.tenant.role_sets[0]) {
  const out: Record<string, { refs: string[]; nav: string[]; blocks: string[] }> = {};
  for (const route of Object.keys(b.pages))
    for (const size of SIZE_CLASSES) {
      const { doc } = compileScreen(b, { roles, size, client, locale: 'en', route }, opts);
      assert.equal(doc.kind, 'screen');
      if (doc.kind !== 'screen') continue;
      const blocks: string[] = [];
      const visit = (v: any) => {
        if (Array.isArray(v)) v.forEach(visit);
        else if (v && typeof v === 'object') {
          if (v.type === 'block') blocks.push(v.block);
          Object.entries(v).forEach(([k, x]) => k !== 'props' && visit(x));
        }
      };
      visit(doc.root);
      out[`${route}@${size}`] = { refs: refsOf(doc).map((r) => `${r.kind}:${r.id}`), nav: doc.nav.items.map((i) => i.route ?? ''), blocks };
    }
  return out;
}

const off = (modules: string[]) => bundleFor(TENANT, (f) => (f.tenant.modules = modules)).bundle;
const roster = core.modules.roster;

test('the module catalogue is the pack manifests', () => {
  assert.ok(roster, 'roster module read from packs/tutoring/modules');
  assert.deepEqual([...roster.entities].sort(), ['cohort', 'learner']);
  assert.ok(core.modules.scheduling.entities.includes('occurrence'));
});

test('two tenants on one build: a module on for one and off for the other, zero code', () => {
  const on = compileAll(bundleFor(TENANT).bundle);
  const without = compileAll(off(['scheduling']));
  const all = (x: typeof on, f: (d: (typeof on)[string]) => string[]) => Object.values(x).flatMap(f);
  // With the roster: its queries, commands and pages are there.
  assert.ok(all(on, (d) => d.refs).some((r) => r.startsWith('query:q.learners')), 'queries with the module on');
  assert.ok(all(on, (d) => d.refs).some((r) => r.startsWith('command:learner.')), 'commands with the module on');
  assert.ok(all(on, (d) => d.nav).includes('page.learners'), 'nav with the module on');
  // Without it: nothing that refers to its entities, no navigation to its pages, its pages are empty.
  const entities = new Set(roster.entities);
  const leaks = all(without, (d) => d.refs).filter((r) => {
    const [kind, id] = r.split(/:(.*)/);
    if (kind === 'command') return entities.has(id.split('.')[0]);
    if (kind === 'query') return entities.has(bundleFor(TENANT).bundle.files.tenant.queries[id]?.entity);
    return false;
  });
  assert.deepEqual(leaks, []);
  // Pages of no module (the agency's settings) stay; every other route offered without the module is one that is
  // offered with every module off too.
  const coreRoutes = new Set(all(compileAll(off([])), (d) => d.nav));
  assert.deepEqual(all(without, (d) => d.nav).filter((r) => !coreRoutes.has(r)), [], 'no route of the module is offered');
  const modulePages = Object.fromEntries(Object.entries(without).filter(([k]) => !coreRoutes.has(k.split('@')[0])));
  assert.deepEqual(all(modulePages, (d) => d.blocks), [], 'its pages show nothing');
  // The other module being off changes nothing here (this tenant does not use it).
  assert.deepEqual(compileAll(off(['roster', 'reporting'])), on);
  // Mutation: with module pruning disabled the documents are the same as with the module on.
  assert.deepEqual(compileAll(off(['scheduling']), { unsafeMutation: 'ignore_modules' }), on);
});

test('blocks a module provides are pruned when it is off', () => {
  const withDemo = (modules: string[]) => {
    const b = off(modules);
    b.core = { ...b.core, modules: { ...b.core.modules, demo: { id: 'demo', entities: [], blocks: ['tile@1'] } } };
    return b;
  };
  const shown = Object.values(compileAll(withDemo(['scheduling', 'roster', 'reporting', 'demo']))).flatMap((d) => d.blocks);
  const hidden = Object.values(compileAll(withDemo(['scheduling', 'roster', 'reporting']))).flatMap((d) => d.blocks);
  assert.ok(shown.includes('tile@1'), 'the tenant config uses the block');
  assert.ok(!hidden.includes('tile@1'), 'the block is pruned with its module off');
  assert.ok(hidden.length > 0, 'the rest of the page stays');
});

test('a module the packs do not declare is refused by the validator', () => {
  const { errors } = bundleFor(TENANT, (f) => (f.tenant.modules = ['roster', 'teleport']));
  assert.deepEqual(errors.filter((e) => e.code === 'ui.module.unknown'), [{ code: 'ui.module.unknown', params: { module: 'teleport' } }]);
  assert.deepEqual(bundleFor(TENANT).errors, []);
});

test('the drop-ins overview goes with the scheduling module, whose route it reads; a tutor keeps it while it is on', () => {
  const tutor = ['tutor'];
  const docs = (modules: string[]) => compileAll(off(modules), {}, tutor);
  const on = docs(['scheduling', 'roster', 'reporting']);
  assert.ok(Object.values(on).some((d) => d.blocks.includes('drop-ins@1')), 'the tutor has the block');
  assert.ok(Object.values(on).some((d) => d.nav.includes('page.drop_ins')), 'and its menu link');
  const gone = docs(['roster', 'reporting']);
  assert.ok(!Object.values(gone).some((d) => d.blocks.includes('drop-ins@1')), 'WITH SCHEDULING OFF THE DROP-INS BLOCK STAYS');
  assert.ok(!Object.values(gone).some((d) => d.nav.includes('page.drop_ins')), 'WITH SCHEDULING OFF THE DROP-INS LINK STAYS');
});
