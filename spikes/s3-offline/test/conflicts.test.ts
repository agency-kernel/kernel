// Conflict rules from the blueprint (ADR 016): last write wins (notes), field merge (contact details),
// server decides (attendance). Two devices edit offline, then reconnect one after the other.
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { T, U, device, sid, sql, synced, teardown, waitFor } from './harness.ts';

after(teardown);

const t1 = T(1);
const coord = U(1, 'coord_a');

async function pair(prefix: string, sub = coord) {
  const a = await device(`${prefix}-a`, sub, t1);
  const b = await device(`${prefix}-b`, sub, t1);
  await a.connect();
  await b.connect();
  await synced(a);
  await synced(b);
  return [a, b] as const;
}

const queueEmpty = (d: Awaited<ReturnType<typeof device>>) => async () => (await d.db.getUploadQueueStats()).count === 0;

test('last write wins on notes', async () => {
  const occ = sid('t1-occ1'); // site 2 in the seed: visible to coord_a
  const [a, b] = await pair('lww');
  try {
    await a.disconnect();
    await b.disconnect();
    await a.db.execute('UPDATE occurrences SET notes = ? WHERE id = ?', ['from A', occ]);
    await b.db.execute('UPDATE occurrences SET notes = ? WHERE id = ?', ['from B', occ]);
    await a.connect();
    await waitFor('A uploaded', queueEmpty(a));
    await b.connect();
    await waitFor('B uploaded', queueEmpty(b));
    const [{ notes }] = await sql('SELECT notes FROM occurrences WHERE tenant_id = $1 AND id = $2', [t1, occ]);
    assert.equal(notes, 'from B');
    for (const d of [a, b]) {
      await waitFor(`${d.name} converged`, async () => (await d.db.getAll<{ notes: string }>('SELECT notes FROM occurrences WHERE id = ?', [occ]))[0]?.notes === 'from B');
    }
  } finally {
    await sql('UPDATE occurrences SET notes = NULL WHERE tenant_id = $1 AND id = $2', [t1, occ]);
    await a.close();
    await b.close();
  }
});

test('field merge on contact details', async () => {
  const party = sid('1-party1'); // site 2
  const [orig] = await sql('SELECT phone, email FROM parties WHERE tenant_id = $1 AND id = $2', [t1, party]);
  const [a, b] = await pair('merge');
  try {
    await a.disconnect();
    await b.disconnect();
    await a.db.execute('UPDATE parties SET phone = ? WHERE id = ?', ['+33 6 11 11 11 11', party]);
    await b.db.execute('UPDATE parties SET email = ? WHERE id = ?', ['new@example.test', party]);
    await a.connect();
    await waitFor('A uploaded', queueEmpty(a));
    await b.connect();
    await waitFor('B uploaded', queueEmpty(b));
    const [row] = await sql('SELECT phone, email FROM parties WHERE tenant_id = $1 AND id = $2', [t1, party]);
    assert.deepEqual(row, { phone: '+33 6 11 11 11 11', email: 'new@example.test' }, 'both fields kept');
    for (const d of [a, b]) {
      await waitFor(`${d.name} converged`, async () => {
        const [r] = await d.db.getAll<{ phone: string; email: string }>('SELECT phone, email FROM parties WHERE id = ?', [party]);
        return r?.phone === row.phone && r?.email === row.email;
      });
    }
  } finally {
    await sql('UPDATE parties SET phone = $3, email = $4 WHERE tenant_id = $1 AND id = $2', [t1, party, orig.phone, orig.email]);
    await a.close();
    await b.close();
  }
});

test('server decides attendance', async () => {
  const tutor = U(1, 'tutor_1');
  const [p] = await sql<{ id: string }>(
    "SELECT id::text FROM participations WHERE tenant_id = $1 AND party_id = $2 AND role = 'provider' AND attendance = 'pending' ORDER BY id LIMIT 1",
    [t1, tutor],
  );
  const d = await device('attendance', tutor, t1);
  try {
    await d.connect();
    await synced(d);
    await waitFor('participation on device', async () => (await d.db.getAll('SELECT id FROM participations WHERE id = ?', [p.id])).length === 1);
    await d.disconnect();
    await d.db.execute('UPDATE participations SET attendance = ? WHERE id = ?', ['absent', p.id]);
    // Meanwhile the office records the attendance on the server.
    await sql("UPDATE participations SET attendance = 'present' WHERE tenant_id = $1 AND id = $2", [t1, p.id]);
    await d.connect();
    await waitFor('uploaded', queueEmpty(d));
    assert.ok(d.results.some((r) => r.outcome === 'kept_server'), 'API reports the server kept its value');
    const [row] = await sql('SELECT attendance FROM participations WHERE tenant_id = $1 AND id = $2', [t1, p.id]);
    assert.equal(row.attendance, 'present');
    await waitFor('device converged', async () => (await d.db.getAll<{ attendance: string }>('SELECT attendance FROM participations WHERE id = ?', [p.id]))[0]?.attendance === 'present');
  } finally {
    await sql("UPDATE participations SET attendance = 'pending' WHERE tenant_id = $1 AND id = $2", [t1, p.id]);
    await d.close();
  }
});
