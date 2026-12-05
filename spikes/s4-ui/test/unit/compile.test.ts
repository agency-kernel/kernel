import { test } from 'node:test';
import assert from 'node:assert/strict';
import { performance } from 'node:perf_hooks';
import { SIZE_CLASSES, type DocNode, type ScreenDoc } from '@s4/schema';
import { compileScreen, countBlocks, docSize, listTenants, LIMITS, walkDoc } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const client = (id: string) => core.clients.find((c) => c.id === id)!;
const blocksOf = (n: DocNode) => {
  const out: string[] = [];
  walkDoc(n, (x) => x.type === 'block' && out.push(x.block));
  return out;
};

test('old client (native-1.0): every node is down-converted, replaced by its fallback or by the update notice', () => {
  const old = client('native-1.0');
  let docs = 0;
  let replaced = 0;
  for (const t of listTenants()) {
    const { bundle } = bundleFor(t);
    for (const roles of bundle.files.tenant.role_sets)
      for (const route of Object.keys(bundle.pages))
        for (const size of SIZE_CLASSES) {
          const { doc } = compileScreen(bundle, { roles, size, client: old, locale: 'en', route });
          assert.equal(doc.kind, 'screen');
          const d = doc as ScreenDoc;
          docs++;
          for (const b of blocksOf(d.root)) assert.ok(old.blocks.includes(b), `${t} ${route}: ${b} sent to a client that lacks it`);
          replaced += d.fallbacks.length;
          for (const fb of d.fallbacks) assert.match(fb.reason.code, /^ui\.(block\.(downgraded|fallback|unsupported)|widget\.fallback)$/);
          // a fallback is reported only for a node that is actually sent (not for one pruned for access)
          const ids = new Set<string>();
          walkDoc(d.root, (x) => ids.add(x.id));
          for (const fb of d.fallbacks) assert.ok(ids.has(fb.node.split('.')[0]), `${t} ${route}@${size} ${roles}: fallback reported for pruned node ${fb.node}`);
        }
  }
  assert.ok(replaced > 0);
  console.log(`OLDCLIENT ${docs} documents, ${replaced} replacements, 0 unsupported blocks sent`);
  // specific paths
  const { bundle: bp } = bundleFor('brightpath');
  const week = compileScreen(bp, { roles: ['tutor'], size: 'compact', client: old, locale: 'en', route: 'page.my_week' }).doc as ScreenDoc;
  assert.deepEqual(week.fallbacks.map((f) => `${f.node}:${f.reason.code}:${f.to}`), ['week_cal:ui.block.fallback:table@1', 'sessions_table:ui.block.downgraded:table@1', 'session_report:ui.block.downgraded:form@1']);
  const plan = compileScreen(bp, { roles: ['planner'], size: 'large', client: old, locale: 'en', route: 'page.planning' }).doc as ScreenDoc;
  const cal = plan.fallbacks.find((f) => f.node === 'cal')!;
  assert.deepEqual(cal.reason, { code: 'ui.block.unsupported', params: { block: 'calendar@1' } });
  const { bundle: nw } = bundleFor('northwind-care');
  const visit = compileScreen(nw, { roles: ['carer'], size: 'compact', client: old, locale: 'en', route: 'page.visit' }).doc as ScreenDoc;
  assert.ok(visit.fallbacks.some((f) => f.node === 'report' && f.to === 'form@1'));
});

test('client below the tenant minimum version gets update_required with a reason code', () => {
  const { bundle } = bundleFor('northwind-care');
  const { doc } = compileScreen(bundle, { roles: ['carer'], size: 'compact', client: client('native-0.9'), locale: 'fr', route: 'page.home' });
  assert.equal(doc.kind, 'update_required');
  assert.deepEqual((doc as any).reason, { code: 'client.version_below_min', params: { min: '1.0.0', current: '0.9.2', platform: 'ios' } });
});

test('budgets: every document <= 32 KB gzipped, <= 40 blocks; compile time', () => {
  let max = { gz: 0, raw: 0, blocks: 0 };
  let n = 0;
  const t0 = performance.now();
  for (const t of listTenants()) {
    const { bundle } = bundleFor(t);
    for (const roles of bundle.files.tenant.role_sets)
      for (const c of core.clients)
        for (const locale of bundle.files.tenant.locales)
          for (const route of Object.keys(bundle.pages))
            for (const size of SIZE_CLASSES) {
              const { doc } = compileScreen(bundle, { roles, size, client: c, locale, route });
              n++;
              if (doc.kind !== 'screen') continue;
              const s = docSize(doc);
              max = { gz: Math.max(max.gz, s.gz), raw: Math.max(max.raw, s.bytes), blocks: Math.max(max.blocks, countBlocks(doc.root)) };
            }
  }
  const ms = performance.now() - t0;
  assert.ok(max.gz <= LIMITS.doc_gz_bytes);
  assert.ok(max.blocks <= LIMITS.blocks);
  console.log(`BUDGET ${n} docs in ${ms.toFixed(0)} ms (${(ms / n).toFixed(3)} ms/doc incl. gzip); max ${max.gz} B gz / ${max.raw} B raw / ${max.blocks} blocks`);
});

test('pruning follows Cedar, size classes follow the config', () => {
  const { bundle: nw } = bundleFor('northwind-care');
  const c = client('web-1');
  const carer = compileScreen(nw, { roles: ['carer'], size: 'compact', client: c, locale: 'en', route: 'page.home' }).doc as ScreenDoc;
  const coord = compileScreen(nw, { roles: ['coordinator'], size: 'large', client: c, locale: 'en', route: 'page.home' }).doc as ScreenDoc;
  assert.equal(carer.page, 'page.round');
  assert.equal(coord.page, 'page.team');
  assert.deepEqual(carer.nav.items.map((i) => i.id), ['round', 'visit', 'me'], 'a footer item is never a bottom tab (the help link)');
  assert.deepEqual(carer.nav.more.map((i) => i.id), ['help'], 'a footer item is never a bottom tab: it goes under "more"');
  assert.ok(!coord.nav.items.some((i) => i.id === 'round'), 'coordinator cannot run q.occurrences.mine_today');
  assert.equal(carer.nav.pattern, 'bottom-tabs');
  assert.equal(coord.nav.pattern, 'sidebar');
  // carer never receives the planning page's structure
  const plan = compileScreen(nw, { roles: ['carer'], size: 'large', client: c, locale: 'en', route: 'page.planning' }).doc as ScreenDoc;
  assert.equal(countBlocks(plan.root), 0);
  // billing tab: Cedar allows coordinators; the carer+coordinator union sees it too
  const team = compileScreen(nw, { roles: ['coordinator'], size: 'large', client: c, locale: 'en', route: 'page.team' }).doc as ScreenDoc;
  assert.ok(JSON.stringify(team.root).includes('"tab_billing"'));

  const { bundle: bp } = bundleFor('brightpath');
  const at = (size: any) => compileScreen(bp, { roles: ['planner'], size, client: c, locale: 'en', route: 'page.planning' }).doc as ScreenDoc;
  const ids = (d: ScreenDoc) => {
    const out: string[] = [];
    walkDoc(d.root, (n) => out.push(n.id));
    return out;
  };
  assert.ok(!ids(at('expanded')).includes('unplanned'));
  assert.ok(ids(at('large')).includes('unplanned'));
  assert.ok(!ids(at('compact')).includes('kpis'));
  assert.ok(JSON.stringify(at('compact').root).includes('"collapse":"sheet"'));
  assert.ok(!JSON.stringify(at('large').root).includes('"collapse":"sheet"'));
  // tutor: invoice void hidden by show_if for finance (no billing.void capability) but still allowed by Cedar
  const inv = compileScreen(bp, { roles: ['finance'], size: 'large', client: c, locale: 'en', route: 'page.invoices' }).doc as ScreenDoc;
  assert.ok(!JSON.stringify(inv.root).includes('invoice.void'));
  const invS = compileScreen(bp, { roles: ['finance'], size: 'large', client: c, locale: 'en', route: 'page.invoices' }, { stripPresentationRules: true }).doc as ScreenDoc;
  assert.ok(JSON.stringify(invS.root).includes('invoice.void'));
});
