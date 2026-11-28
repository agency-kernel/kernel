// Revocation: removing a row scope, a role or the whole membership removes the rows from the device on next sync
// (time measured). Revoking the user's token stops sync when it expires; the app then clears the device.
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { revoke, unrevoke } from '../tools/jwt-issuer.ts';
import { SITE, T, U, device, ms, sql, synced, teardown, waitFor } from './harness.ts';

after(teardown);

const t1 = T(1);
const coord = U(1, 'coord_a');

async function count(d: Awaited<ReturnType<typeof device>>, where = '1=1', p: unknown[] = []) {
  return (await d.db.getAll(`SELECT id FROM occurrences WHERE ${where}`, p)).length;
}

test('removing one site scope removes that site rows; removing every role empties the device', async () => {
  const d = await device('revoke-scope', coord, t1);
  try {
    await d.connect();
    await synced(d);
    await waitFor('site 2 rows', async () => (await count(d, 'site_id = ?', [SITE(1, 2)])) > 0);
    const before = await count(d);

    let t0 = Date.now();
    await sql("DELETE FROM user_roles WHERE tenant_id = $1 AND user_id = $2 AND scope_site = $3", [t1, coord, SITE(1, 2)]);
    await waitFor('site 2 rows gone', async () => (await count(d, 'site_id = ?', [SITE(1, 2)])) === 0);
    console.log(`[revocation] site scope removed -> rows gone from device in ${ms(t0)}`);
    assert.ok((await count(d, 'site_id = ?', [SITE(1, 1)])) > 0, 'site 1 must stay');
    assert.ok((await count(d)) < before);

    t0 = Date.now();
    await sql('DELETE FROM user_roles WHERE tenant_id = $1 AND user_id = $2', [t1, coord]);
    await waitFor('all rows gone', async () => {
      for (const t of ['occurrences', 'participations', 'parties']) if ((await d.ids(t)).length) return false;
      return true;
    });
    console.log(`[revocation] membership removed -> device empty in ${ms(t0)}`);
  } finally {
    await sql(
      `INSERT INTO user_roles (tenant_id, user_id, role, scope_site) VALUES ($1, $2, 'coordinator', $3), ($1, $2, 'coordinator', $4)
       ON CONFLICT DO NOTHING`,
      [t1, coord, SITE(1, 1), SITE(1, 2)],
    );
    await d.close();
  }
});

test('revoked token: sync stops at expiry, new server rows never arrive, the app clears the device', async () => {
  const tutor = U(1, 'tutor_1');
  const d = await device('revoke-token', tutor, t1, { ttl: 20 });
  const newId = '0190a000-0000-7000-8000-0000000000aa';
  try {
    await d.connect();
    await synced(d);
    assert.ok((await count(d)) > 0);
    const t0 = Date.now();
    revoke(tutor);
    // The service only checks the token; it cannot see our deny list. Sync stops when the token expires.
    await waitFor('disconnected after expiry', async () => !d.db.currentStatus.connected, 45_000);
    console.log(`[revocation] token revoked -> sync stopped in ${ms(t0)} (token ttl 20 s)`);
    await sql(
      `INSERT INTO occurrences (tenant_id, id, site_id, provider_id, starts_at, ends_at, status, title)
       VALUES ($1, $2, $3, $4, now(), now() + interval '1 hour', 'planned', 'after revocation')`,
      [t1, newId, SITE(1, 1), tutor],
    );
    await new Promise((r) => setTimeout(r, 3000));
    assert.equal((await d.db.getAll('SELECT id FROM occurrences WHERE id = ?', [newId])).length, 0, 'row synced after revocation');
    // Rows already on the device stay until the app clears them: the app does this when credentials are refused.
    await d.db.disconnectAndClear();
    assert.equal(await count(d), 0);
  } finally {
    unrevoke(tutor);
    await sql('DELETE FROM occurrences WHERE tenant_id = $1 AND id = $2', [t1, newId]);
    await d.close();
  }
});
