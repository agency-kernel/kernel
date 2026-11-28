// Tenant isolation on the device, and "sync config equals API visibility" for sample users.
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { SYNCED, T, U, apiVisible, device, ms, sql, synced, teardown, waitFor } from './harness.ts';

after(teardown);

const users = [
  { label: 't1 coord_a (sites 1+2)', sub: U(1, 'coord_a'), tid: T(1) },
  { label: 't1 coord_b (site 3)', sub: U(1, 'coord_b'), tid: T(1) },
  { label: 't1 tutor_1 (own, not archived)', sub: U(1, 'tutor_1'), tid: T(1) },
  { label: 't2 coord_a', sub: U(2, 'coord_a'), tid: T(2) },
  { label: 'multi as t1', sub: U(1, 'multi'), tid: T(1) },
  { label: 'multi as t2', sub: U(2, 'multi'), tid: T(2) },
];

for (const u of users) {
  test(`device rows = API visibility, one tenant only: ${u.label}`, async () => {
    const d = await device(`iso-${u.sub.slice(0, 8)}-${u.tid.slice(0, 4)}`, u.sub, u.tid);
    try {
      const t0 = Date.now();
      await d.connect();
      await synced(d);
      for (const table of SYNCED) {
        const expected = await apiVisible(u.sub, u.tid, table);
        await waitFor(`${table} equal`, async () => JSON.stringify(await d.ids(table)) === JSON.stringify(expected));
        const tenants = await d.db.getAll<{ tenant_id: string }>(`SELECT DISTINCT tenant_id FROM ${table}`);
        assert.ok(tenants.every((r) => r.tenant_id === u.tid), `${table}: another tenant's rows on the device`);
        assert.ok(expected.length > 0, `${table}: sample user should see something`);
      }
      // Server-only column never reaches the device.
      const cols = await d.db.getAll<{ name: string }>("SELECT name FROM pragma_table_info('occurrences')");
      assert.ok(!cols.some((c) => c.name === 'data'), 'server-only column data synced');
      console.log(`[isolation] ${u.label}: equal to API visibility in ${ms(t0)}`);
    } finally {
      await d.close();
    }
  });
}

test('the replication role bypasses RLS (why the sync config is the boundary)', async () => {
  const [r] = await sql<{ rolbypassrls: boolean; rolreplication: boolean }>(
    "SELECT rolbypassrls, rolreplication FROM pg_roles WHERE rolname = 'powersync_role'",
  );
  assert.equal(r.rolbypassrls, true);
  assert.equal(r.rolreplication, true);
  const pub = await sql<{ tablename: string }>("SELECT tablename FROM pg_publication_tables WHERE pubname = 'powersync' ORDER BY 1");
  const names = pub.map((p) => p.tablename);
  assert.ok(!names.includes('user_roles') && !names.includes('api_idempotency'), 'server-only tables published');
  assert.ok(names.includes('sync_scopes') && names.includes('parties') && names.some((n) => n.startsWith('occurrences_p')));
});
