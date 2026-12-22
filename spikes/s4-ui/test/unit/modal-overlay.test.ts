// G-RESP-4: where Tab goes at the edges of a modal overlay.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { wrapTab } from '../../web/src/blocks/overlay/logic.ts';

test('G-RESP-4: Tab wraps from the last to the first, Shift+Tab from the first or the overlay to the last', () => {
  assert.equal(wrapTab(2, 3, false), 0);
  assert.equal(wrapTab(0, 3, true), 2);
  assert.equal(wrapTab(-1, 3, true), 2);
  assert.equal(wrapTab(1, 3, false), null);
  assert.equal(wrapTab(1, 3, true), null);
  assert.equal(wrapTab(-1, 3, false), null);
  assert.equal(wrapTab(-1, 0, false), -1);
  assert.equal(wrapTab(-1, 0, true), -1);
});

test('G-RESP-4: every overlay example is a valid region node', async () => {
  const { readFileSync } = await import('node:fs');
  const { join } = await import('node:path');
  const { parse } = await import('yaml');
  const { Node } = await import('@s4/schema');
  const cases = parse(readFileSync(join(import.meta.dirname, '..', '..', 'web/src/blocks/overlay/examples.yaml'), 'utf8')).cases;
  for (const c of cases) assert.ok(Node.safeParse(c.node).success, c.id);
});
