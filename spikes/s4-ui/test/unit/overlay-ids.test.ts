// k-overlay-in-apps (ADR 030 decision 11, item 1): one set of ids. A pack page's node ids (packs/<pack>/ui/pages, what
// the console lists and the overlay names) are the ids of the app page with the same page id in every tenant of that
// pack, so a published change reaches the node it names; and a pack node's fields are fields of that app node. The
// gaps of today are listed and may only shrink: a gap fixed must leave the list, a new one fails. A pack page a
// tenant leaves out on purpose is listed with its reason; any other missing page is a gap.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';

const ROOT = join(import.meta.dirname, '..', '..', '..', '..');
const TENANTS = join(import.meta.dirname, '..', '..', 'fixtures', 'tenants');
/** tenant/page: the pack node ids its app page does not have yet ('(no page)': no app page of that id at all). */
const GAPS: Record<string, string[]> = {
  'lumen-learning/page.learners': ['filters'],
  'lumen-learning/page.sessions': ['(no page)'],
  'oakridge-tutoring/page.reports': ['detail', 'record', 'scores', 'trail', 'write_form'],
};
/** tenant/page/node: the pack node's fields its app node does not show yet. */
const FIELD_GAPS: Record<string, string[]> = {
  'lumen-learning/page.learners/detail': ['notes'],
  'oakridge-tutoring/page.learners/filters': ['site_id'],
};
/** tenant/page: a pack page the tenant leaves out on purpose, and why. */
const LEFT_OUT: Record<string, string> = {
  'lumen-learning/page.reports': 'the reporting module is off for this tenant (tenant.yaml modules)',
};

/** The nodes of a pack page tree (`id` plus `block` or `children`) or of an app layout (`id` plus `type`). */
function nodes(n: unknown, isNode: (o: any) => boolean, out = new Map<string, any>()): Map<string, any> {
  if (Array.isArray(n)) for (const v of n) nodes(v, isNode, out);
  else if (n && typeof n === 'object') {
    const o = n as any;
    if (typeof o.id === 'string' && isNode(o)) out.set(o.id, o);
    for (const v of Object.values(o)) nodes(v, isNode, out);
  }
  return out;
}
/** The fields a node shows: the names in its `fields`, `columns` and card `meta` lists, a `{ field }` anywhere below
 *  it, and the field a card or detail names as its `title`, `subtitle` or `badge`. */
const ONE = new Set(['field', 'title', 'subtitle', 'badge']);
const LIST = new Set(['fields', 'columns', 'meta']);
function fields(n: unknown, out = new Set<string>()): Set<string> {
  if (Array.isArray(n)) for (const v of n) fields(v, out);
  else if (n && typeof n === 'object') {
    for (const [k, v] of Object.entries(n)) {
      if (ONE.has(k) && typeof v === 'string') out.add(v);
      if (LIST.has(k) && Array.isArray(v)) for (const f of v) if (typeof f === 'string') out.add(f);
      fields(v, out);
    }
  }
  return out;
}
const packNode = (o: any) => 'block' in o || 'children' in o;
const appNode = (o: any) => typeof o.type === 'string';

function survey() {
  const pages: Record<string, string[]> = {};
  const flds: Record<string, string[]> = {};
  for (const pack of readdirSync(join(ROOT, 'packs'))) {
    const dir = join(ROOT, 'packs', pack, 'ui', 'pages');
    if (!existsSync(dir)) continue;
    for (const f of readdirSync(dir)) {
      const p = parse(readFileSync(join(dir, f), 'utf8'));
      const want = nodes(p.root, packNode);
      for (const t of readdirSync(TENANTS)) {
        const ty = join(TENANTS, t, 'tenant.yaml');
        if (!existsSync(ty) || parse(readFileSync(ty, 'utf8')).pack !== pack) continue;
        const key = `${t}/${p.id}`;
        const dirp = join(TENANTS, t, 'pages');
        const app = (existsSync(dirp) ? readdirSync(dirp) : []).map((g) => parse(readFileSync(join(dirp, g), 'utf8'))).find((q) => q?.id === p.id);
        if (!app) {
          if (!LEFT_OUT[key]) pages[key] = ['(no page)'];
          continue;
        }
        const have = nodes(app.layout, appNode);
        const missing = [...want.keys()].filter((id) => !have.has(id)).sort();
        if (missing.length) pages[key] = missing;
        for (const [id, pn] of want) {
          const an = have.get(id);
          if (!an || !Array.isArray(pn.fields)) continue;
          const shown = fields(an);
          const lacks = pn.fields.filter((x: string) => !shown.has(x)).sort();
          if (lacks.length) flds[`${key}/${id}`] = lacks;
        }
      }
    }
  }
  return { pages, flds };
}

test('overlay-in-apps: every pack page has its app page, and every pack node id is a node of it (gaps listed, only shrinking)', () => {
  assert.deepEqual(survey().pages, GAPS, 'OVERLAY IDS: A PACK PAGE OR NODE ID MISSING FROM THE APP (or a listed gap was fixed: drop it from GAPS)');
});

test("overlay-in-apps: a pack node's fields are fields of its app node (gaps listed, only shrinking)", () => {
  assert.deepEqual(survey().flds, FIELD_GAPS, "OVERLAY FIELDS: A PACK NODE'S FIELD MISSING FROM ITS APP NODE (or a listed gap was fixed: drop it)");
});
