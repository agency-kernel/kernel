import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { buildBundle, FIXTURES, loadCore, loadTenant, loadYaml, validateBundle, type Bundle } from '@s4/compiler';
import type { ReasonCode } from '@s4/schema';

import { withPeopleContract } from '../people-fixture.ts';

/** The core fixtures, with the people list contract until the pack serves it (test/people-fixture.ts). */
export const core = withPeopleContract(loadCore());

export function bundleFor(name: string, mutate?: (files: ReturnType<typeof loadTenant>) => void): { bundle: Bundle; errors: ReasonCode[] } {
  const files = structuredClone(loadTenant(name));
  mutate?.(files);
  const { bundle, errors } = buildBundle(core, files);
  return { bundle, errors: [...errors, ...validateBundle(bundle)] };
}

const page = (id: string, layout: any, data?: any) => ({ format: 'ui/1', id, route: `/${id}`, title: 'Generated', ...(data ? { data } : {}), layout });

/** Broken fixtures declare intent; big trees are generated here instead of hand-written YAML. */
function generate(g: any, files: any) {
  const firstQuery = Object.keys(files.tenant.queries)[0];
  const tile = (i: number, label: any = 'x') => ({ type: 'block', id: `t${i}`, block: 'tile@1', props: { query: firstQuery, label, value: files.tenant.queries[firstQuery].fields[0] } });
  if (g.kind === 'depth') {
    let n: any = tile(0);
    for (let i = g.levels; i >= 1; i--) n = { type: 'stack', id: `s${i}`, children: [n] };
    files.pages[g.page] = page(g.page, n);
  } else if (g.kind === 'tiles') {
    files.pages[g.page] = page(g.page, { type: 'grid', id: 'root', children: Array.from({ length: g.count }, (_, i) => tile(i)) });
  } else if (g.kind === 'queries') {
    const qs = Object.keys(files.tenant.queries);
    const data = Object.fromEntries(Array.from({ length: g.count }, (_, i) => [`d${i}`, { query: qs[i % qs.length] }]));
    files.pages[g.page] = page(g.page, { type: 'stack', id: 'root', children: [tile(0)] }, data);
  } else if (g.kind === 'big_doc') {
    // pseudo-random literal labels (incompressible-ish), as a tenant pasting long text would produce
    let seed = 7;
    const rnd = () => ((seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff), seed);
    const text = () => Array.from({ length: g.label_bytes }, () => 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 '[(rnd() >>> 16) % 63]).join('');
    if (!g.locale) {
      files.pages[g.page] = page(g.page, { type: 'stack', id: 'root', children: Array.from({ length: g.blocks }, (_, i) => tile(i, text())) });
    } else {
      // labels are translation keys, long in one locale only, on blocks shown at one size class only
      const hideElsewhere = Object.fromEntries(['compact', 'medium', 'expanded', 'large', 'xlarge'].filter((s) => s !== g.only).map((s) => [s, { hidden: true }]));
      const kids = Array.from({ length: g.blocks }, (_, i) => {
        for (const l of files.tenant.locales) files.i18n[l] = { ...files.i18n[l], [`big.${i}`]: l === g.locale ? text() : 'x' };
        return { ...tile(i, { t: `big.${i}` }), at: hideElsewhere };
      });
      files.pages[g.page] = page(g.page, { type: 'stack', id: 'root', children: [tile(999), ...kids] });
    }
  } else if (g.kind === 'fallback_queries') {
    const qs = Object.keys(files.tenant.queries);
    const data = Object.fromEntries(Array.from({ length: g.data }, (_, i) => [`d${i}`, { query: qs[i % qs.length] }]));
    const kids = Array.from({ length: g.blocks }, (_, i) => {
      const q = qs[i % qs.length];
      const f = files.tenant.queries[q].fields[0];
      return {
        type: 'block', id: `c${i}`, block: 'calendar@1',
        props: { query: q, views: ['agenda'], event: { title: f, start: f, end: f } },
        fallback: { block: 'table@1', props: { query: qs[(i + 1) % qs.length], columns: [files.tenant.queries[qs[(i + 1) % qs.length]].fields[0]] } },
      };
    });
    files.pages[g.page] = page(g.page, { type: 'stack', id: 'root', children: kids }, data);
  }
}

export function loadBroken(): { file: string; expect: string[]; errors: ReasonCode[] }[] {
  const dir = join(FIXTURES, 'broken');
  return readdirSync(dir)
    .sort()
    .map((f) => {
      const spec = loadYaml(join(dir, f));
      const { errors } = bundleFor(spec.base, (files) => {
        if (spec.page_patch) {
          const p = files.pages[spec.page_patch.page];
          p.patch = [...(p.patch ?? []), ...spec.page_patch.ops];
        }
        if (spec.theme_set) Object.assign(files.theme.set, spec.theme_set);
        if (spec.nav_items) files.navigation.items.push(...spec.nav_items);
        if (spec.nav_search) files.navigation.search = spec.nav_search;
        if (spec.generate) generate(spec.generate, files);
      });
      return { file: f, expect: [spec.expect].flat(), errors };
    });
}
