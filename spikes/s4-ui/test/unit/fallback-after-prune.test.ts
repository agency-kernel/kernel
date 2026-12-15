// A block the principal may not read is pruned before any client fallback (g-native-fallback-after-prune): an older
// client that lacks the block must not get an "update the app" notice in its place, which a newer client would never
// show (the block is pruned there), and which tells the reader that something is hidden from them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import type { ScreenDoc } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const clientOf = (id: string) => core.clients.find((c) => c.id === id)!;
const noHistory = (f: any) => (f.cedar.roles.tutor.queries = f.cedar.roles.tutor.queries.filter((q: string) => q !== 'q.report_section.history'));
function report(client: string, patch?: (f: any) => void) {
  const { bundle, errors } = bundleFor('oakridge-tutoring', patch);
  assert.deepEqual(errors, []);
  return compileScreen(bundle, { roles: ['tutor'], size: 'large', client: clientOf(client), locale: 'en', route: 'page.report', params: { id: 'rs1' } } as any);
}
const ids = (n: any): string[] => (n && typeof n === 'object' ? [...(typeof n.id === 'string' ? [n.id] : []), ...Object.values(n).flatMap(ids)] : []);

test('an older client gets the update notice for a block it lacks only when the principal may read that block', () => {
  const r = report('native-1.0');
  const doc = r.doc as ScreenDoc;
  assert.ok(doc.fallbacks.some((f) => f.node === 'trail' && f.to === 'notice@1'), 'the readable history becomes an update notice');
});

test('a block the principal may not read is pruned for access before the update notice, as on a newer client', () => {
  const old = report('native-1.0', noHistory);
  const doc = old.doc as ScreenDoc;
  assert.ok(!doc.fallbacks.some((f) => f.node === 'trail'), 'no fallback is recorded for it');
  assert.ok(!ids(doc.root).includes('trail'), 'no node is sent for it');
  assert.ok(!JSON.stringify(doc.root).includes('notice.update_app') && !JSON.stringify(doc.root).includes('history@1'));
  assert.ok((old.compiler as any).pruned.some((p: any) => p.node === 'trail' && p.reason === 'access'), 'pruned for access');
  // the same as a client that has the block: pruned there too, and the tabs left are the same
  const fresh = report('native-1.4', noHistory);
  assert.ok((fresh.compiler as any).pruned.some((p: any) => p.node === 'trail' && p.reason === 'access'));
  assert.deepEqual(ids(doc.root).filter((i) => !ids((fresh.doc as ScreenDoc).root).includes(i)), []);
});

// Review round 1 (#67): the check runs once, before the client branch picks a downgrade, an authored fallback or the
// update notice, so none of them stands in for a block the principal may not read.
const findNode = (n: any, id: string): any => (n && typeof n === 'object' ? (n.id === id ? n : Object.values(n).map((v) => findNode(v, id)).find(Boolean)) : undefined);
const withTrailFallback = (f: any) => (findNode(f.pages['page.report'], 'trail').fallback = { block: 'notice@1', props: { label: 'History needs a newer app' } });

test('a block the principal may not read is pruned for access before its authored fallback', () => {
  const readable = report('native-1.0', withTrailFallback).doc as ScreenDoc;
  assert.ok(readable.fallbacks.some((f) => f.node === 'trail' && f.reason.code === 'ui.block.fallback'), 'a reader gets the authored fallback');
  const old = report('native-1.0', (f) => (withTrailFallback(f), noHistory(f)));
  const doc = old.doc as ScreenDoc;
  assert.ok(!doc.fallbacks.some((f) => f.node === 'trail'), 'no fallback is recorded for it');
  assert.ok(!ids(doc.root).includes('trail') && !JSON.stringify(doc.root).includes('History needs a newer app'), 'nothing is sent for it');
  assert.ok((old.compiler as any).pruned.some((p: any) => p.node === 'trail' && p.reason === 'access'), 'pruned for access');
  const fresh = report('native-1.4', (f) => (withTrailFallback(f), noHistory(f)));
  assert.ok((fresh.compiler as any).pruned.some((p: any) => p.node === 'trail' && p.reason === 'access'), 'as on a client that has the block');
});

// a form value read from the record the form edits (`row.subject`), which only the form's own record query resolves
const rowBound = (f: any) => (findNode(f.pages['page.report'], 'write_form').props.values = { subject: 'row.subject' });

test('a form the principal may write is still downgraded on an older client: its row bindings resolve in the check', () => {
  const fresh = report('native-1.4', rowBound);
  assert.ok(ids((fresh.doc as ScreenDoc).root).includes('write_form'), 'the form is readable where the client has form@2');
  const r = report('native-1.0', rowBound);
  const doc = r.doc as ScreenDoc;
  assert.ok(doc.fallbacks.some((f) => f.node === 'write_form' && f.to === 'form@1'), 'form@2 becomes form@1');
  assert.ok(ids(doc.root).includes('write_form'));
  assert.ok(!(r.compiler as any).pruned.some((p: any) => p.node === 'write_form'), 'not pruned');
});
