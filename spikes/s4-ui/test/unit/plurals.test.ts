// G-PCL-7: a count string takes its singular where the language reads the count as one ("1 actif", not "1 actifs"):
// the `<key>.one` text, chosen by the locale's plural rule, and the plural `<key>` from 2 (and wherever no `.one` exists).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { countText, pluralOne } from '@s4/runtime';
import { bellState } from '../../web/src/shell/bell.ts';
import { bundleFor } from './helpers.ts';

const core = (l: string) => parse(readFileSync(join(import.meta.dirname, '..', '..', 'fixtures', 'core', `i18n.${l}.yaml`), 'utf8')) as Record<string, string>;
const ctxOf = (locale: string) => {
  const strings = core(locale);
  return { locale, s: (k: string, f?: string) => strings[k] ?? f ?? k };
};

test('the plural rule of the locale: English one is 1, French one is 0 and 1; an unknown locale falls back to 1', () => {
  assert.deepEqual([0, 1, 2].map((n) => pluralOne('en', n)), [false, true, false]);
  assert.deepEqual([0, 1, 2].map((n) => pluralOne('fr', n)), [true, true, false]);
  assert.deepEqual([1, 2].map((n) => pluralOne('not a locale!', n)), [true, false]);
});

test('a French filter count reads "1 actif" and "2 actifs"; the singular comes from the core strings', () => {
  const fr = ctxOf('fr');
  assert.equal(countText(fr, 'filter.panel.count', 1, '{n} set'), '1 actif');
  assert.equal(countText(fr, 'filter.panel.count', 2, '{n} set'), '2 actifs');
  assert.equal(countText(fr, 'table.filters_active', 1), 'Filtres, 1 actif');
  assert.equal(countText(fr, 'bulk.selected', 1), '1 sélectionné');
  assert.equal(countText(fr, 'bulk.selected', 3), '3 sélectionnés');
  assert.equal(countText(fr, 'import.read', 1), '1 ligne lue.');
});

test('English keeps one text where it has no singular, and takes it where it does', () => {
  const en = ctxOf('en');
  assert.equal(countText(en, 'filter.panel.count', 1, '{n} set'), '1 set');
  assert.equal(countText(en, 'import.go', 1), 'Import 1 row');
  assert.equal(countText(en, 'import.go', 2), 'Import 2 rows');
  // A tenant string without a singular keeps its one text for every count; the fallback still applies.
  assert.equal(countText({ locale: 'fr', s: (k, f) => f ?? k }, 'filter.panel.count', 1, '{n} set'), '1 set');
});

test('a capped count keeps its own {n} (the inbox "9+"), the singular chosen by the count', () => {
  const fr = ctxOf('fr');
  assert.equal(countText(fr, 'inbox.unread_count', 1, undefined, { n: '1' }), '1 non lu');
  assert.equal(countText(fr, 'inbox.unread_count', 12, undefined, { n: '9+' }), '9+ non lus');
});

test("the bell's name takes the singular for one unread message", () => {
  const fr = core('fr');
  const read = (n: number) => ({ items: Array.from({ length: n }, (_, i) => ({ id: String(i), read: false })), more: false }) as any;
  const name = (n: number) => bellState(read(n), 'Messages', fr['shell.bell.unread'], fr['shell.bell.unread.one'], 'fr').name;
  assert.equal(name(1), 'Messages, 1 non lu');
  assert.equal(name(2), 'Messages, 2 non lus');
});

test("a tenant's count text without its singular stays the tenant's for one too; a singular it sets is used", () => {
  const { bundle } = bundleFor('oakridge-tutoring', (f) => {
    f.i18n.fr = { ...f.i18n.fr, 'import.read': '{n} ligne(s) lue(s).', 'filter.panel.count': '{n} actif(s)', 'bulk.selected': '{n} choisis', 'bulk.selected.one': '{n} choisi' };
  });
  const strings = bundle.strings.fr;
  const fr = { locale: 'fr', s: (k: string, f?: string) => strings[k] ?? f ?? k };
  assert.equal(countText(fr, 'import.read', 1), '1 ligne(s) lue(s).', "the tenant's wording, not the core's singular");
  assert.equal(countText(fr, 'filter.panel.count', 1), '1 actif(s)');
  assert.equal(countText(fr, 'bulk.selected', 1), '1 choisi', "the tenant's own singular");
  assert.equal(countText(fr, 'table.filters_active', 1), 'Filtres, 1 actif', 'a count the tenant leaves alone keeps the core singular');
});
