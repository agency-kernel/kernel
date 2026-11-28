// Replication slot retention: one active PowerSync slot, retained WAL and lag stay small after a burst of writes,
// and the disk guard (max_slot_wal_keep_size) is set so a dead sync service can never fill the primary's disk.
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { T, sql, teardown, waitFor } from './harness.ts';

after(teardown);

const SLOT_SQL = `SELECT slot_name, active, wal_status,
    pg_wal_lsn_diff(pg_current_wal_lsn(), restart_lsn)::bigint AS retained_bytes,
    pg_wal_lsn_diff(pg_current_wal_lsn(), confirmed_flush_lsn)::bigint AS lag_bytes
  FROM pg_replication_slots WHERE slot_type = 'logical' AND plugin = 'pgoutput'`;

test('one active slot, small retained WAL and lag after 2,000 writes, disk guard set', async () => {
  const [guard] = await sql<{ setting: string }>("SELECT setting FROM pg_settings WHERE name = 'max_slot_wal_keep_size'");
  assert.notEqual(guard.setting, '-1', 'max_slot_wal_keep_size must be set');

  const slots = await sql(SLOT_SQL);
  assert.equal(slots.length, 1, `expected one logical slot, got ${slots.map((s) => s.slot_name).join(', ')}`);
  assert.equal(slots[0].active, true);

  const t1 = T(1);
  for (let i = 0; i < 20; i++) {
    await sql(
      `UPDATE occurrences SET notes = 'burst ' || $2 || ' ' || g FROM generate_series(1, 100) g
       WHERE tenant_id = $1 AND id = (SELECT id FROM occurrences WHERE tenant_id = $1 ORDER BY id OFFSET g % 50 LIMIT 1)`,
      [t1, i],
    );
  }
  const after = await waitFor('lag back under 1 MB', async () => {
    const [s] = await sql(SLOT_SQL);
    return Number(s.lag_bytes) < 1 << 20 ? s : false;
  }, 30_000);
  console.log(
    `[slot] ${after.slot_name}: wal_status=${after.wal_status} retained=${(Number(after.retained_bytes) / 1024).toFixed(0)} kB lag=${(Number(after.lag_bytes) / 1024).toFixed(0)} kB guard=${guard.setting} MB`,
  );
  assert.equal(after.wal_status, 'reserved');
  assert.ok(Number(after.retained_bytes) < 64 << 20, 'retained WAL under 64 MB');
  await sql('UPDATE occurrences SET notes = NULL WHERE tenant_id = $1', [t1]);
});
