// The drop-ins block keeps itself up to date (f-permanences): when it reads again, what stays on screen meanwhile,
// and an older answer never replaces a newer one.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { DropIns } from '@s4/runtime';
import { followDropIns, REREAD_MS } from '../../web/src/blocks/drop-ins/live.ts';

const answer = (id: string): DropIns => ({ current: [], next: { id, title: id, audience: null, starts_at: '', ends_at: '', time_zone: null, places: null } });
const settle = () => new Promise<void>((r) => setImmediate(r));

test('follows the drop-ins: every minute and when shown again; not while hidden, nor once stopped; a failed read keeps the screen', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  let shown = () => {};
  const doc = { hidden: false, addEventListener: (_: string, f: () => void) => void (shown = f), removeEventListener: () => void (shown = () => {}) };
  let reads = 0;
  let fail = false;
  let got = 0;
  const stop = followDropIns(async () => { reads += 1; if (fail) throw new Error('offline'); return answer('a'); }, () => (got += 1), doc);
  await settle();
  assert.deepEqual([reads, got], [1, 1], 'reads at once');
  t.mock.timers.tick(REREAD_MS - 1);
  await settle();
  assert.equal(reads, 1);
  t.mock.timers.tick(1);
  await settle();
  assert.equal(reads, 2, 'THE LIST IS READ AGAIN EVERY MINUTE');
  doc.hidden = true;
  shown();
  t.mock.timers.tick(3_600_000);
  await settle();
  assert.equal(reads, 2, 'a hidden page reads nothing');
  doc.hidden = false;
  shown();
  await settle();
  assert.equal(reads, 3, 'BACK IN FRONT, THE LIST IS READ AT ONCE');
  fail = true;
  t.mock.timers.tick(REREAD_MS);
  await settle();
  assert.deepEqual([reads, got], [4, 3], 'A READ THAT DOES NOT REACH THE SERVER CHANGES NOTHING ON SCREEN');
  fail = false;
  t.mock.timers.tick(REREAD_MS);
  await settle();
  assert.deepEqual([reads, got], [5, 4], 'and is tried again');
  stop();
  t.mock.timers.tick(3_600_000);
  await settle();
  assert.equal(reads, 5, 'stopped');
});

test('an answer overtaken by a later read is dropped', async () => {
  const answers: ((v: DropIns) => void)[] = [];
  const got: string[] = [];
  let shown = () => {};
  const doc = { hidden: false, addEventListener: (_: string, f: () => void) => void (shown = f), removeEventListener() {} };
  const stop = followDropIns(() => new Promise((r) => answers.push(r)), (r) => got.push((r as DropIns).next!.id), doc);
  shown(); // back in front while the first read is slow
  answers[1](answer('new'));
  await settle();
  answers[0](answer('old'));
  await settle();
  assert.deepEqual(got, ['new'], 'AN OLDER ANSWER REPLACES A NEWER ONE');
  stop();
});

test('a refusal is an answer: it is shown, not kept back', async () => {
  const got: unknown[] = [];
  const stop = followDropIns(async () => ({ error: { code: 'access.denied', params: {} } }), (r) => got.push(r), { hidden: true, addEventListener() {}, removeEventListener() {} });
  await settle();
  assert.equal(got.length, 1);
  stop();
});
