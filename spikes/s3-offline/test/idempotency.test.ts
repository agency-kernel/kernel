// Idempotency keys are bound to (tenant, user, key) and to the op itself; transient database errors are never
// stored as rejections.
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { T, U, admin, opKey, sid, sql, teardown, upload } from './harness.ts';

after(teardown);

const t1 = T(1);
const occ = sid('t1-occ3'); // site 1: visible to coord_a and to multi in tenant 1
const notesOp = (key: string, notes: string) => ({ key, op: 'PATCH', table: 'occurrences', id: occ, data: { notes } });
const notes = async () => (await sql('SELECT notes FROM occurrences WHERE tenant_id = $1 AND id = $2', [t1, occ]))[0].notes;

test('shared tablet: the op counter restarts under the same client id for another user; no result crosses users', async () => {
  const key = `${opKey('tablet')}:1`;
  const a = await upload(U(1, 'coord_a'), t1, [notesOp(key, 'by user A')]);
  assert.equal(a.body.results[0].outcome, 'applied');
  const b = await upload(U(1, 'multi'), t1, [notesOp(key, 'by user B')]);
  const rb = b.body.results[0];
  assert.equal(rb.outcome, 'applied', JSON.stringify(rb));
  assert.notEqual(rb.replayed, true, "user B got user A's stored result");
  assert.equal(await notes(), 'by user B');
  await sql('UPDATE occurrences SET notes = NULL WHERE tenant_id = $1 AND id = $2', [t1, occ]);
});

test('same user, same key, different op: rejected with a reason code, nothing applied', async () => {
  const key = opKey('reuse');
  const sub = U(1, 'coord_a');
  assert.equal((await upload(sub, t1, [notesOp(key, 'first')])).body.results[0].outcome, 'applied');
  const same = (await upload(sub, t1, [notesOp(key, 'first')])).body.results[0];
  assert.equal(same.replayed, true, 'an identical retry is a replay');
  const r = (await upload(sub, t1, [notesOp(key, 'different')])).body.results[0];
  assert.equal(r.outcome, 'rejected', JSON.stringify(r));
  assert.equal(r.status, 409);
  assert.equal(r.reason, 'idempotency_key_mismatch');
  assert.equal(await notes(), 'first');
  await sql('UPDATE occurrences SET notes = NULL WHERE tenant_id = $1 AND id = $2', [t1, occ]);
});

test('a lock timeout aborts the batch with 5xx and is not stored; the retry applies the write', async () => {
  const key = opKey('lock');
  const sub = U(1, 'coord_a');
  const locker = await admin().connect();
  try {
    await locker.query('BEGIN');
    await locker.query('SELECT 1 FROM occurrences WHERE tenant_id = $1 AND id = $2 FOR UPDATE', [t1, occ]);
    const release = setTimeout(() => locker.query('ROLLBACK').catch(() => {}), 4000);
    const first = await upload(sub, t1, [notesOp(key, 'after lock')]);
    clearTimeout(release);
    await locker.query('ROLLBACK').catch(() => {});
    assert.ok(first.status >= 500, `expected 5xx, got ${first.status} ${JSON.stringify(first.body)}`);
  } finally {
    locker.release();
  }
  const [{ n }] = await sql<{ n: number }>('SELECT count(*)::int AS n FROM api_idempotency WHERE tenant_id = $1 AND key = $2', [t1, key]);
  assert.equal(n, 0, 'transient error stored under the key');
  const retry = (await upload(sub, t1, [notesOp(key, 'after lock')])).body.results[0];
  assert.equal(retry.outcome, 'applied', JSON.stringify(retry));
  assert.equal(await notes(), 'after lock');
  await sql('UPDATE occurrences SET notes = NULL WHERE tenant_id = $1 AND id = $2', [t1, occ]);
});
