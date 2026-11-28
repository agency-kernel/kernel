// Forged or edited client input changes nothing: connection params, subscription params, a token signed with
// another key, and a valid token for a tenant where the user has no role.
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { generateKeys, signWith } from '../tools/jwt-issuer.ts';
import { SYNCED, T, U, apiVisible, device, sql, synced, teardown, waitFor } from './harness.ts';

after(teardown);

const sub = U(1, 'coord_a');

test('connection and subscription parameters naming another tenant change nothing', async () => {
  const d = await device('forged-params', sub, T(1));
  try {
    await d.connect({ params: { tid: T(2), tenant_id: T(2), user_id: U(2, 'coord_a') } });
    await synced(d);
    for (const name of SYNCED) {
      // Ask explicitly for another tenant's data through a stream subscription parameter.
      const s = await d.db.syncStream(name, { tid: T(2), tenant_id: T(2) }).subscribe();
      await s.waitForFirstSync().catch(() => {});
    }
    for (const table of SYNCED) {
      const expected = await apiVisible(sub, T(1), table);
      await waitFor(`${table} equal`, async () => JSON.stringify(await d.ids(table)) === JSON.stringify(expected));
      const other = await d.db.getAll(`SELECT id FROM ${table} WHERE tenant_id <> ?`, [T(1)]);
      assert.equal(other.length, 0, `${table}: forged parameter leaked rows`);
    }
  } finally {
    await d.close();
  }
});

test('a token signed with a foreign key syncs nothing', async () => {
  const k = generateKeys();
  const forged = signWith(k.privatePem, k.jwks.keys[0].kid, { sub: U(2, 'coord_a'), tid: T(2) });
  const d = await device('forged-key', U(2, 'coord_a'), T(2), { tokenFn: async () => forged });
  try {
    await d.connect();
    await new Promise((r) => setTimeout(r, 4000));
    for (const table of SYNCED) assert.equal((await d.ids(table)).length, 0, `${table}: forged token synced rows`);
    assert.equal(d.db.currentStatus.hasSynced, false);
  } finally {
    await d.close();
  }
});

test('a valid token for a tenant where the user has no role syncs nothing', async () => {
  // coord_a of tenant 1 presents a correctly signed token claiming tenant 3 (e.g. an issuer bug).
  const [{ n }] = await sql<{ n: number }>('SELECT count(*)::int AS n FROM user_roles WHERE tenant_id = $1 AND user_id = $2', [T(3), sub]);
  assert.equal(n, 0);
  const d = await device('forged-tenant', sub, T(3));
  try {
    await d.connect();
    await synced(d);
    for (const table of SYNCED) assert.equal((await d.ids(table)).length, 0, `${table}: rows without a scope`);
  } finally {
    await d.close();
  }
});
