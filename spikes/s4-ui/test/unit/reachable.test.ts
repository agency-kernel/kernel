// Which pages one principal may open (compiler/src/reachable.ts): kept from one document of a build to the next, only
// when certain, and never changing a document.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { Reach } from '@s4/compiler/src/reachable.ts';
import { SIZE_CLASSES } from '@s4/schema';
import { core } from './helpers';

/** Resolves pages by hand: each says what it asks of others and whether something on it is the reader's. */
function reader(pages: Record<string, (ok: (p: string) => boolean) => boolean>, kept: Map<string, boolean>) {
  const resolved: string[] = [];
  const reach = new Reach(kept);
  const ok = (p: string): boolean => reach.ok(p, () => (resolved.push(p), pages[p](ok)));
  return { ok, resolved };
}

test('pages that link to each other are resolved once for all documents', () => {
  const kept = new Map<string, boolean>();
  const pages = { home: (ok: any) => ok('list'), list: (ok: any) => [ok('home'), ok('one')].some(Boolean), one: (ok: any) => (ok('list'), true) };
  assert.equal(reader(pages, kept).ok('home'), true);
  const next = reader(pages, kept);
  assert.equal(next.ok('list'), true);
  assert.deepEqual(next.resolved, [], 'A CERTAIN ANSWER IS ASKED AGAIN');
});

test('an answer that took a closed page for open is not kept; the closed page is, and settles the rest', () => {
  const kept = new Map<string, boolean>();
  // `back` holds nothing but its link to `shut`, which holds nothing of the reader's
  const pages = { shut: (ok: any) => (ok('back'), false), back: (ok: any) => ok('shut') };
  const first = reader(pages, kept);
  assert.equal(first.ok('shut'), false);
  assert.equal(first.ok('back'), true, 'as before within the one document');
  assert.deepEqual([...kept], [['shut', false]], 'A HOPE IS KEPT AS CERTAIN');
  assert.equal(reader(pages, kept).ok('back'), false);
  assert.equal(kept.get('back'), false, 'THE REST IS NEVER SETTLED');
});

test('what rests on an answer not decided yet is not kept', () => {
  const kept = new Map<string, boolean>();
  const reach = new Reach(kept);
  reach.ok('page', () => (reach.rests('undecided'), false));
  assert.equal(kept.has('page'), false, 'AN UNDECIDED ANSWER IS KEPT');
  reach.ok('other', () => reach.ok('page', () => true));
  assert.equal(kept.has('other'), false, 'AN UNDECIDED ANSWER IS KEPT ONE LINK ON');
});

test('every document of an agency is the same with the answers kept and without', () => {
  const { bundle } = buildBundle(core, loadTenant('oakridge-tutoring'));
  const reachable = new Map();
  for (const roles of bundle.files.tenant.role_sets)
    for (const size of SIZE_CLASSES)
      for (const route of Object.keys(bundle.pages)) {
        const sel = { roles, size, client: core.clients[0], locale: 'en', route };
        assert.deepEqual(compileScreen(bundle, sel, { reachable }).doc, compileScreen(bundle, sel).doc, `KEPT ANSWERS CHANGE A DOCUMENT: ${roles} ${size} ${route}`);
      }
  assert.equal(reachable.size, bundle.files.tenant.role_sets.length * SIZE_CLASSES.length, 'ONE READER GETS THE ANSWERS OF ANOTHER');
});
