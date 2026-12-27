// G-PCW-58 (k-app-texts-once): a built document leaves its locale's fixed runtime texts (RUNTIME_FAMILIES) to one file
// per tenant and locale; it keeps only the labels of the commands and module routes it names, which are pruned by role.
// The file must be the same for every document of its locale (role, page, size class and client alike), and it must
// never hold a command's or a route's label: those reach only a role that may use them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SIZE_CLASSES } from '@s4/schema';
import { compileScreen, listTenants, RUNTIME_FAMILIES, splitTexts } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const docsOf = (name: string) => {
  const { bundle } = bundleFor(name);
  const files = (bundle as any).files;
  const out: { locale: string; doc: any }[] = [];
  const routes = Object.keys(bundle.pages).slice(0, 4);
  for (const roles of files.tenant.role_sets as string[][])
    for (const client of core.clients)
      for (const locale of files.tenant.locales as string[])
        for (const route of routes)
          for (const size of [SIZE_CLASSES[0], SIZE_CLASSES[SIZE_CLASSES.length - 1]]) {
            const { doc } = compileScreen(bundle, { roles, size, client, locale, route });
            if (doc.kind === 'screen') out.push({ locale, doc });
          }
  return out;
};

for (const name of listTenants())
  test(`TEXTS ONCE ${name}: ONE TEXTS FILE PER LOCALE, NO LABEL OF A COMMAND OR ROUTE IN IT`, () => {
    const byLocale = new Map<string, string>();
    const docs = docsOf(name);
    assert.ok(docs.length > 0);
    for (const { locale, doc } of docs) {
      const split = splitTexts(doc);
      assert.match(split.doc.texts!, new RegExp(`^${locale}-[0-9a-f]{8}$`), 'the document names its locale file');
      assert.deepEqual(Object.keys(split.texts).filter((k) => /^(command|call)\./.test(k)), [], 'TEXTS ONCE: NO COMMAND OR ROUTE LABEL IN THE SHARED FILE');
      assert.deepEqual(Object.keys(split.doc.strings).filter((k) => RUNTIME_FAMILIES.test(k)), [], 'TEXTS ONCE: THE DOCUMENT KEEPS NO FIXED FAMILY');
      assert.deepEqual(Object.keys(split.texts).filter((k) => !RUNTIME_FAMILIES.test(k)), [], 'TEXTS ONCE: THE FILE HOLDS ONLY FIXED FAMILIES');
      assert.deepEqual({ ...split.texts, ...split.doc.strings }, doc.strings, 'joined again, the strings are the whole');
      const text = JSON.stringify(split.texts);
      assert.equal(byLocale.get(locale) ?? text, text, 'TEXTS ONCE: EVERY DOCUMENT OF A LOCALE CARRIES THE SAME TEXTS');
      byLocale.set(locale, text);
    }
  });

// pre-review #2: an open app must never join a new build's documents to an earlier build's texts
test('TEXTS ONCE: A CHANGED TEXT NAMES ANOTHER FILE', () => {
  const { bundle } = bundleFor('oakridge-tutoring');
  const { doc } = compileScreen(bundle, { roles: (bundle as any).files.tenant.role_sets[0], size: SIZE_CLASSES[0], client: core.clients[0], locale: 'en', route: Object.keys(bundle.pages)[0] });
  assert.equal(doc.kind, 'screen');
  const a = splitTexts(doc as any).doc.texts;
  const key = Object.keys((doc as any).strings).find((k) => k.startsWith('runtime.'))!;
  const b = splitTexts({ ...(doc as any), strings: { ...(doc as any).strings, [key]: 'Another wording' } }).doc.texts;
  assert.equal(splitTexts(doc as any).doc.texts, a, 'the same texts name the same file');
  assert.notEqual(b, a, 'TEXTS ONCE: A CHANGED TEXT NAMES ANOTHER FILE');
});
