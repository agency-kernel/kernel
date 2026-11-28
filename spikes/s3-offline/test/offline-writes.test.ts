// 50 offline mutations, reconnect: applied in order, retries after a 5xx are not duplicated, one write the API
// rejects does not block the queue.
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { uuidv7 } from '../shared/uuidv7.ts';
import { SITE, T, U, device, ms, sql, stubApi, synced, teardown, waitFor } from './harness.ts';

after(teardown);

test('50 offline writes replayed in order, no duplicates after 5xx, one rejection does not block', async () => {
  const t1 = T(1);
  const coord = U(1, 'coord_a');
  const d = await device('offline-50', coord, t1);
  const api = await stubApi();
  const created: string[] = [];
  try {
    await d.connect();
    await synced(d);
    await d.disconnect(); // offline from here

    // 20 inserts (client UUIDv7 ids), 1 insert outside the user's scope (site 3: rejected), 29 note updates.
    for (let i = 0; i < 20; i++) {
      const id = uuidv7();
      created.push(id);
      await d.db.execute(
        `INSERT INTO occurrences (id, tenant_id, site_id, provider_id, starts_at, ends_at, status, title, notes)
         VALUES (?, ?, ?, NULL, '2026-12-24T08:00:00Z', '2026-12-24T09:00:00Z', 'planned', ?, NULL)`,
        [id, t1, SITE(1, 1), `offline ${i}`],
      );
    }
    const rejectedId = uuidv7();
    await d.db.execute(
      `INSERT INTO occurrences (id, tenant_id, site_id, starts_at, ends_at, status, title)
       VALUES (?, ?, ?, '2026-12-24T08:00:00Z', '2026-12-24T09:00:00Z', 'planned', 'outside scope')`,
      [rejectedId, t1, SITE(1, 3)],
    );
    const target = created[0];
    for (let i = 1; i <= 29; i++) await d.db.execute('UPDATE occurrences SET notes = ? WHERE id = ?', [`note v${i}`, target]);
    const queued = await d.db.getUploadQueueStats();
    assert.equal(queued.count, 50);

    // Reconnect with two failures: one before commit, one after commit (response lost: the classic duplicate).
    api.faults.failBefore = 1;
    api.faults.failAfterCommit = 1;
    const t0 = Date.now();
    await d.connect();
    await waitFor('upload queue empty', async () => (await d.db.getUploadQueueStats()).count === 0, 60_000);
    console.log(`[offline] 50 writes uploaded in ${ms(t0)} (2 injected 5xx, ${api.stats.uploads} upload calls)`);

    const log = await sql<{ key: string; outcome: string; row_id: string }>(
      "SELECT key, outcome, row_id::text FROM api_write_log WHERE tenant_id = $1 AND key LIKE $2 ORDER BY seq",
      [t1, `${await d.db.getClientId()}:%`],
    );
    const firstSeen = log; // replays are answered from api_idempotency and never logged or applied again
    assert.equal(firstSeen.length, 50, 'each op processed exactly once');
    const opNo = (k: string) => Number(k.split(':')[1]);
    assert.deepEqual(firstSeen.map((l) => opNo(l.key)), [...firstSeen.map((l) => opNo(l.key))].sort((a, b) => a - b), 'order');
    assert.equal(firstSeen.filter((l) => l.outcome === 'rejected').length, 1);
    assert.equal(firstSeen.find((l) => l.outcome === 'rejected')?.row_id, rejectedId);
    // The batch whose response was lost was sent again and answered from the idempotency table.
    const dups = d.results.filter((r) => r.replayed).length;
    assert.ok(dups > 0, 'the retried batch was answered from the idempotency table');
    console.log(`[offline] ${dups} ops answered as replays on retry, none applied twice`);

    const server = await sql<{ n: number }>('SELECT count(*)::int AS n FROM occurrences WHERE tenant_id = $1 AND id = ANY($2::uuid[])', [t1, created]);
    assert.equal(server[0].n, 20, 'no duplicate inserts');
    const [{ notes }] = await sql<{ notes: string }>('SELECT notes FROM occurrences WHERE tenant_id = $1 AND id = $2', [t1, target]);
    assert.equal(notes, 'note v29', 'last write applied last');
    const rej = await d.db.getAll<{ status: number }>('SELECT status FROM rejected_writes');
    assert.equal(rej.length, 1);
    assert.equal(rej[0].status, 403);
    // The rejected row disappears from the device once the server's checkpoint arrives (it never existed there).
    await waitFor('rejected row removed locally', async () => (await d.db.getAll('SELECT id FROM occurrences WHERE id = ?', [rejectedId])).length === 0);
  } finally {
    await sql('DELETE FROM occurrences WHERE tenant_id = $1 AND id = ANY($2::uuid[])', [t1, created]);
    await d.close();
  }
});
