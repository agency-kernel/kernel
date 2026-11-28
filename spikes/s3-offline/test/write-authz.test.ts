// Write path is authorized by action (create / edit / delete), not by read visibility, with the archived forbid,
// per-role writable fields, and a re-check of the row after the write (it must still be editable by the writer).
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { uuidv7 } from '../shared/uuidv7.ts';
import { SITE, T, U, opKey, sid, sql, teardown, upload } from './harness.ts';

after(teardown);

const t1 = T(1);
const coord = U(1, 'coord_a'); // sites 1 and 2
const tutor = U(1, 'tutor_1');

async function one(sub: string, op: Record<string, unknown>) {
  const r = await upload(sub, t1, [{ key: opKey(), ...op }]);
  assert.equal(r.status, 200, `upload status ${r.status}: ${JSON.stringify(r.body)}`);
  return r.body.results[0] as { outcome: string; status?: number; reason?: string };
}
const rejected = (r: { outcome: string; status?: number }, status = 403) => {
  assert.equal(r.outcome, 'rejected', JSON.stringify(r));
  assert.equal(r.status, status, JSON.stringify(r));
};
const row = async (table: string, id: string) =>
  (await sql(`SELECT * FROM ${table} WHERE tenant_id = $1 AND id = $2`, [t1, id]))[0];

// Seed facts: occ<o> is at site 1 + o % 3, provider tutor_(1 + o % 2), archived when o % 10 = 0.
const tutorOwnOcc = sid('t1-occ2'); // site 3, tutor_1, planned
const coordOcc = sid('t1-occ3'); // site 1, tutor_2, planned
const archivedOcc = sid('t1-occ10'); // site 2, tutor_1, archived

test('tutor cannot create an occurrence, even one naming themself as provider', async () => {
  const id = uuidv7();
  const r = await one(tutor, {
    op: 'PUT', table: 'occurrences', id,
    data: { site_id: SITE(1, 3), provider_id: tutor, starts_at: '2026-12-24T08:00:00Z', ends_at: '2026-12-24T09:00:00Z', status: 'planned', title: 'self-made' },
  });
  rejected(r);
  assert.equal(await row('occurrences', id), undefined);
});

test('delete is denied by default: tutor cannot delete own occurrence, participation or party record', async () => {
  const [p] = await sql<{ id: string }>("SELECT id::text FROM participations WHERE tenant_id = $1 AND party_id = $2 LIMIT 1", [t1, tutor]);
  for (const [table, id] of [['occurrences', tutorOwnOcc], ['participations', p.id], ['parties', tutor]] as const) {
    rejected(await one(tutor, { op: 'DELETE', table, id, data: null }));
    assert.ok(await row(table, id), `${table} row deleted`);
  }
});

test('coordinator cannot delete participations or parties (no delete action)', async () => {
  const [p] = await sql<{ id: string }>('SELECT id::text FROM participations WHERE tenant_id = $1 AND site_id = $2 LIMIT 1', [t1, SITE(1, 1)]);
  rejected(await one(coord, { op: 'DELETE', table: 'participations', id: p.id, data: null }));
  const [party] = await sql<{ id: string }>('SELECT id::text FROM parties WHERE tenant_id = $1 AND site_id = $2 LIMIT 1', [t1, SITE(1, 1)]);
  rejected(await one(coord, { op: 'DELETE', table: 'parties', id: party.id, data: null }));
});

test('archived occurrences are read-only, also for coordinators', async () => {
  rejected(await one(coord, { op: 'PATCH', table: 'occurrences', id: archivedOcc, data: { notes: 'edit archived' } }));
  rejected(await one(coord, { op: 'DELETE', table: 'occurrences', id: archivedOcc, data: null }));
  const r = await row('occurrences', archivedOcc);
  assert.equal(r.notes, null);
});

test('coordinator cannot move an occurrence out of their scope', async () => {
  rejected(await one(coord, { op: 'PATCH', table: 'occurrences', id: coordOcc, data: { site_id: SITE(1, 3) } }));
  rejected(await one(coord, { op: 'PATCH', table: 'occurrences', id: coordOcc, data: { site_id: uuidv7() } }));
  assert.equal((await row('occurrences', coordOcc)).site_id, SITE(1, 1));
});

test('tutor cannot hand an occurrence to another tutor or edit fields outside their role', async () => {
  rejected(await one(tutor, { op: 'PATCH', table: 'occurrences', id: tutorOwnOcc, data: { provider_id: U(1, 'tutor_2') } }));
  rejected(await one(tutor, { op: 'PATCH', table: 'occurrences', id: tutorOwnOcc, data: { site_id: SITE(1, 1) } }));
  const r = await row('occurrences', tutorOwnOcc);
  assert.equal(r.provider_id, tutor);
  assert.equal(r.site_id, SITE(1, 3));
});

test('allowed writes still pass', async () => {
  const id = uuidv7();
  const created = await one(coord, {
    op: 'PUT', table: 'occurrences', id,
    data: { site_id: SITE(1, 1), starts_at: '2026-12-24T08:00:00Z', ends_at: '2026-12-24T09:00:00Z', status: 'planned', title: 'coord made' },
  });
  assert.equal(created.outcome, 'applied', JSON.stringify(created));
  assert.equal((await one(coord, { op: 'PATCH', table: 'occurrences', id, data: { site_id: SITE(1, 2) } })).outcome, 'applied');
  assert.equal((await one(tutor, { op: 'PATCH', table: 'occurrences', id: tutorOwnOcc, data: { notes: 'tutor note' } })).outcome, 'applied');
  assert.equal((await one(coord, { op: 'DELETE', table: 'occurrences', id, data: null })).outcome, 'applied');
  assert.equal(await row('occurrences', id), undefined);
  await sql('UPDATE occurrences SET notes = NULL WHERE tenant_id = $1 AND id = $2', [t1, tutorOwnOcc]);
});
