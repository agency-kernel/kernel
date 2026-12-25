// The create button follows who creates which kind of record (`create.by_role`, runtime/src/creates.ts).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { offersCreate } from '../../runtime/src/creates';

test('a list narrowed to one kind offers its create only to who creates that kind', () => {
  const answer = { can: { create: true }, creates: { kind: ['tutor'] } };
  assert.equal(offersCreate(answer, { 'f.kind': 'tutor' }), true);
  assert.equal(offersCreate(answer, { 'f.kind': 'learner' }), false, 'BUTTON FOLLOWS THE KIND');
  assert.equal(offersCreate(answer, { 'f.kind': 'learner,tutor' }), true);
  assert.equal(offersCreate(answer, {}), true);
  assert.equal(offersCreate(answer, { 'f.status': 'active' }), true);
});

test('without kinds the list answer decides, and no answer offers nothing', () => {
  assert.equal(offersCreate({ can: { create: true } }, { 'f.kind': 'learner' }), true);
  assert.equal(offersCreate({ can: { create: false }, creates: { kind: ['tutor'] } }, { 'f.kind': 'tutor' }), false);
  assert.equal(offersCreate({}, {}), false);
  assert.equal(offersCreate(null, {}), false);
});
