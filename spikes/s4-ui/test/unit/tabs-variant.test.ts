// G-PCC-PW8: a page's tabs node takes `variant: scroll` itself, at every size; the strip then scrolls sideways
// instead of wrapping. Before, only an `at` override per size class could name it, and the node refused the key.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const web = core.clients.find((c) => c.id === 'web-1')!;
const note = (id: string) => ({ type: 'block', id, block: 'notice@1', props: { label: id } });
const withTabs = (extra: Record<string, unknown>) =>
  bundleFor(TENANT, (f: any) =>
    f.pages['page.sessions'].layout.children.push({ type: 'tabs', id: 'tv', tabs: [{ id: 'a', label: 'A', children: [note('na')] }, { id: 'b', label: 'B', children: [note('nb')] }], ...extra }),
  );
const tabsAt = (b: any, size: string) =>
  (compileScreen(b.bundle, { roles: ['coordinator'], size, client: web, locale: 'en', route: 'page.sessions' } as any).doc as any).root.children.find((n: any) => n.id === 'tv');

test('G-PCC-PW8 a tabs node takes variant scroll and the compiled tabs carry it at every size', () => {
  const b = withTabs({ variant: 'scroll' });
  assert.deepEqual(b.errors, [], 'PW8: THE TABS NODE TAKES A VARIANT');
  for (const size of ['compact', 'medium', 'expanded']) assert.equal(tabsAt(b, size).variant, 'scroll', `PW8: SCROLL AT ${size.toUpperCase()}`);
  assert.equal(tabsAt(withTabs({}), 'expanded').variant, undefined, 'without one, no variant');
});

test('G-PCC-PW8 only a variant the renderers know; a size class override still wins', () => {
  assert.ok(withTabs({ variant: 'zigzag' }).errors.some((e: any) => e.code === 'ui.schema.invalid'), 'PW8: AN UNKNOWN VARIANT IS REFUSED');
  const b = withTabs({ at: { compact: { variant: 'wrap' } }, variant: 'scroll' });
  assert.equal(tabsAt(b, 'compact').variant, 'wrap', 'the override for its size class');
  assert.equal(tabsAt(b, 'expanded').variant, 'scroll');
});
