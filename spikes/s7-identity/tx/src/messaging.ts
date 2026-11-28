// Messaging recipient resolution. Reads only verified ContactPoints in the tenant (inside a TenantTx), never the
// identity account or its login fields. A Party with no reachable ContactPoint goes to a guardian or to nobody.
import type pg from 'pg';
import { Refusal } from './problems.ts';

export type Channel = 'email' | 'sms';
export type Recipient = { party_id: string; channel: Channel; value: string; via: 'self' | 'guardian'; guardian_of?: string };

async function own(c: pg.PoolClient, partyId: string, channel: Channel) {
  const r = await c.query(
    `SELECT value FROM contact_points WHERE party_id = $1 AND channel = $2 AND verified ORDER BY id LIMIT 1`,
    [partyId, channel]);
  return r.rows[0]?.value as string | undefined;
}

// guardianTypes: relationship types that carry legal authority to be contacted for the Party (pack config).
export async function resolveRecipient(c: pg.PoolClient, partyId: string, channel: Channel, guardianTypes: string[]): Promise<Recipient> {
  const v = await own(c, partyId, channel);
  if (v) return { party_id: partyId, channel, value: v, via: 'self' };
  const g = await c.query(
    `SELECT from_party FROM relationships
      WHERE to_party = $1 AND type = ANY($2) AND legal_authority AND (valid_to IS NULL OR valid_to > now())
      ORDER BY id`, [partyId, guardianTypes]);
  for (const row of g.rows) {
    const gv = await own(c, row.from_party, channel);
    if (gv) return { party_id: row.from_party, channel, value: gv, via: 'guardian', guardian_of: partyId };
  }
  throw new Refusal('messaging.no_contact_point', { party_id: partyId, channel });
}
