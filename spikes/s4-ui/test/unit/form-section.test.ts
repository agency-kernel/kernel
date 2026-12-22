// G-UIK-1: form section props and their layout helpers; the inline drawer presentation reaches the document.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { BLOCK_PROPS, Node } from '@s4/schema';
import { fieldSpan, isCard } from '../../web/src/blocks/form-section/logic.ts';

const SPIKE = join(import.meta.dirname, '..', '..');

test('G-UIK-1: every form-section example is valid (form@2 props, or a region node)', () => {
  const cases = parse(readFileSync(join(SPIKE, 'web/src/blocks/form-section/examples.yaml'), 'utf8')).cases;
  for (const c of cases) {
    const ok = c.node.type === 'block' ? BLOCK_PROPS['form@2'].safeParse(c.node.props).success : Node.safeParse(c.node).success;
    assert.ok(ok, c.id);
  }
});

test('G-UIK-1: a field spans at most its group\'s columns; one column draws no span', () => {
  assert.equal(fieldSpan(2, 3), 2);
  assert.equal(fieldSpan(4, 3), 3);
  assert.equal(fieldSpan(3, 1), undefined);
  assert.equal(fieldSpan(1, 3), undefined);
  assert.equal(fieldSpan(undefined, 3), undefined);
  assert.ok(isCard({ variant: 'card' }));
  assert.equal(isCard({}), false);
});

test('G-UIK-1: section and span props stay closed and bounded', () => {
  const ok = (layout: unknown) => BLOCK_PROPS['form@2'].safeParse({ entity: 'learner', mode: 'create', layout }).success;
  assert.ok(ok([{ group: 'A', variant: 'card', icon: 'user', description: 'd', fields: [{ field: 'a', span: 4 }] }]));
  assert.equal(ok([{ variant: 'box', fields: ['a'] }]), false);
  assert.equal(ok([{ fields: [{ field: 'a', span: 5 }] }]), false);
  assert.equal(ok([{ colour: 'red', fields: ['a'] }]), false);
});
