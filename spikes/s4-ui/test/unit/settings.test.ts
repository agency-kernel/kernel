// Agency settings (page.settings, settings@1): the page is linked only to whom Cedar lets read the settings (link
// target pruning on the block's `settings` query), and a settings query is the settings API's, not a record's.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const client = core.clients.find((c) => c.id === 'web-1')!;
const navFor = (roles: string[], mutate?: Parameters<typeof bundleFor>[1]) => {
  const { bundle, errors } = bundleFor(TENANT, mutate);
  assert.deepEqual(errors, []);
  return compileScreen(bundle, { roles, size: 'expanded', client, locale: 'en', route: 'page.sessions' in bundle.pages ? 'page.sessions' : 'page.learners' }).doc as any;
};
const linked = (doc: any) => (doc.nav?.items ?? []).map((i: any) => i.route ?? i.target?.route).filter(Boolean);

test('the settings page is linked to every role that may read the settings, and to no other', () => {
  for (const role of ['manager', 'coordinator', 'tutor']) assert.ok(linked(navFor([role])).includes('page.settings'), `${role} reads the settings`);
  // the same agency where tutors may not read them: no link, and the page itself has nothing for them
  const noTutor = (f: any) => {
    f.cedar.roles.tutor.queries = f.cedar.roles.tutor.queries.filter((q: string) => q !== 'q.settings');
  };
  assert.ok(!linked(navFor(['tutor'], noTutor)).includes('page.settings'), 'no link without the query');
  const { bundle } = bundleFor(TENANT, noTutor);
  const page = compileScreen(bundle, { roles: ['tutor'], size: 'expanded', client, locale: 'en', route: 'page.settings' }).doc as any;
  assert.ok(!JSON.stringify(page.root ?? {}).includes('q.settings'), 'the settings block is pruned from the page');
});

test('a settings query is not a record query: no fields, filters or params, and no entity contract', () => {
  const { errors } = bundleFor(TENANT, (f: any) => {
    f.tenant.queries['q.settings'].fields = ['value'];
  });
  assert.deepEqual(
    errors.map((e) => e.code),
    ['ui.query.unknown_field'],
  );
  const ok = bundleFor(TENANT);
  assert.deepEqual(ok.errors, [], 'the declared settings query (entity `settings`, no blueprint) is valid');
});

test('every core string the web renderer asks for by key reaches the documents', async () => {
  const { readdirSync, readFileSync } = await import('node:fs');
  const dir = new URL('../../web/src/', import.meta.url);
  // `ctx.s('family.key'` and `ctx.s(`family.${x}`` (the family is what the compiler filters on)
  const families = new Set<string>();
  for (const f of readdirSync(dir).filter((x) => x.endsWith('.tsx'))) for (const m of readFileSync(new URL(f, dir), 'utf8').matchAll(/ctx\.s\(\s*['`]([a-z_]+)\./g)) families.add(m[1]);
  // over every tenant, role and page: some families (`command.<id>`) ship only where the document names one
  const shipped = new Set<string>();
  for (const tenant of ['oakridge-tutoring', 'northwind-care', 'brightpath', 'lumen-learning']) {
    const { bundle } = bundleFor(tenant);
    for (const role of bundle.files.tenant.roles)
      for (const route of Object.keys(bundle.pages)) {
        const doc = compileScreen(bundle, { roles: [role], size: 'expanded', client, locale: 'en', route }).doc as any;
        for (const k of Object.keys(doc.strings ?? {})) shipped.add(k.split('.')[0]);
      }
  }
  const declared = new Set(Object.keys(core.i18n.en).map((k) => k.split('.')[0]));
  const missing = [...families].filter((f) => declared.has(f) && !shipped.has(f));
  assert.deepEqual(missing, [], `string families the renderer reads but the compiler does not ship: ${missing.join(', ')}`);
});

test("G-PCC-PW13: the settings are read and changed in the reader's language, as the metadata is", async () => {
  const { createRecordsApi } = await import('@s4/runtime');
  const real = globalThis.fetch;
  const urls: string[] = [];
  globalThis.fetch = (async (u: string) => {
    urls.push(u);
    return new Response(JSON.stringify({ items: [], version: 0 }));
  }) as any;
  try {
    const t = { tenant: 't', commands: {}, queries: { 'q.settings': { kind: 'settings' } }, cedar: { roles: { manager: { queries: ['q.settings'], attributes: { capabilities: [], org_units: [] } } } } } as any;
    for (const [opts, q] of [[{ locale: 'fr' }, '?locale=fr'], [{}, '']] as const) {
      urls.length = 0;
      const api = createRecordsApi(t, ['manager'], 'http://api.test', 'tok', opts);
      await api.settings('q.settings');
      await api.patchSettings({ version: 0, values: {} }, { dryRun: true });
      assert.equal(urls[0], `http://api.test/v1/settings${q}`, 'SETTINGS READ IN THE LOCALE');
      assert.equal(urls[1], `http://api.test/v1/settings?dry_run=true${q.replace('?', '&')}`, 'SETTINGS CHANGE ANSWERS IN THE LOCALE');
    }
  } finally {
    globalThis.fetch = real;
  }
});
