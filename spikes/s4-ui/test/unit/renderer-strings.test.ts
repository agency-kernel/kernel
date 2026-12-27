// G-UX-4: the renderers' own texts. Every key a web or native renderer asks for by literal key (`ctx.s('key', 'English
// default')`) has an English and a French text in the core i18n files, with the same placeholders, and sits in a
// family that ships to the document; a French document carries the French text, so no English default shows.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { RUNTIME_FAMILIES, compileScreen } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const i18n = (l: string) => parse(readFileSync(join(SPIKE, 'fixtures', 'core', `i18n.${l}.yaml`), 'utf8')) as Record<string, string>;
const holes = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

/** Every literal key passed to `s(...)` (ctx.s, or a local `s`) or to `countText(ctx, ...)` (G-PCL-7) in the renderers'
 *  sources, tests left out. */
function askedKeys(): Map<string, string> {
  const out = new Map<string, string>();
  const walk = (dir: string) => {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      const p = join(dir, e.name);
      if (e.isDirectory()) walk(p);
      else if (/\.tsx?$/.test(e.name) && !/\.test\./.test(e.name))
        for (const m of readFileSync(p, 'utf8').matchAll(/\b(?:s\(|countText\(\s*\w+,)\s*(['"])([a-z_]+(?:\.[a-z0-9_]+)+)\1/g)) out.set(m[2], p.slice(SPIKE.length + 1));
    }
  };
  for (const d of ['web/src', 'runtime/src', 'native/src']) walk(join(SPIKE, d));
  return out;
}

test('every key a renderer asks for has an English and a French text with the same placeholders', () => {
  const [en, fr] = [i18n('en'), i18n('fr')];
  const asked = askedKeys();
  assert.ok(asked.size > 100, `the scan finds the renderers' keys (${asked.size})`);
  const missing = [...asked].filter(([k]) => !(k in en) || !(k in fr)).map(([k, f]) => `${k} (${f})`);
  assert.deepEqual(missing, [], 'renderer keys without an English or a French text');
  for (const k of asked.keys()) assert.deepEqual(holes(fr[k]), holes(en[k]), `${k}: placeholders`);
});

test('G-PCL-7: a count text read through countText is scanned, and every singular text has its plural key and placeholders', () => {
  const asked = askedKeys();
  for (const k of ['filter.panel.count', 'table.filters_active', 'bulk.selected', 'import.go', 'inbox.unread_count']) assert.ok(asked.has(k), k);
  for (const l of ['en', 'fr']) {
    const t = i18n(l);
    const ones = Object.keys(t).filter((k) => k.endsWith('.one'));
    assert.ok(ones.length >= (l === 'fr' ? 7 : 2), `${l}: the singular texts (${ones})`);
    for (const k of ones) {
      const base = k.slice(0, -'.one'.length);
      assert.ok(base in t, `${l}: ${k} without ${base}`);
      assert.deepEqual(holes(t[k]), holes(t[base]), `${l}: ${k} placeholders`);
    }
  }
});

test('every key a renderer asks for ships to the document', () => {
  const unshipped = [...askedKeys().keys()].filter((k) => !RUNTIME_FAMILIES.test(k));
  assert.deepEqual(unshipped, [], 'renderer keys outside every shipped family');
});

test('a French document carries the French texts of the import, order, chart and table controls', () => {
  const web = core.clients.find((c) => c.id === 'web-1')!;
  const { bundle, errors } = bundleFor('northwind-care', () => {});
  assert.deepEqual(errors, []);
  const doc: any = compileScreen(bundle, { roles: ['carer'], size: 'compact', client: web, locale: 'fr', route: 'page.home' }).doc;
  assert.equal(doc.strings['import.title'], 'Importer depuis un fichier');
  assert.equal(doc.strings['order.up'], 'Monter');
  assert.equal(doc.strings['chart.empty'], "Rien à afficher pour l'instant.");
  assert.equal(doc.strings['compare.title'], 'Côte à côte');
  assert.equal(doc.strings['quiz.again'], 'Recommencer');
  assert.equal(doc.strings['table.next'], 'Suivant');
  assert.equal(doc.strings['weekly.title'], 'Horaires de la semaine');
});
