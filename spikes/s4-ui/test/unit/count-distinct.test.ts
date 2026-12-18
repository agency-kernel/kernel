// G-PCA2-7: a count query's `distinct` arg (a chart series counting the distinct pupils of the sessions per site)
// reaches the records count route, next to `by`; an unknown arg still never does.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRecordsApi } from '@s4/runtime';

const tenant = { tenant: 't', commands: [], queries: { sessions_count: { entity: 'occurrence', kind: 'count', fields: ['count'] } } } as any;

test('G-PCA2-7: distinct reaches the count route with by; an unknown arg does not', async () => {
  const real = globalThis.fetch;
  const sent: string[] = [];
  globalThis.fetch = (async (u: string) => (sent.push(String(u)), new Response(JSON.stringify({ total: 2, by: { site_id: { s1: 2 } } })))) as any;
  try {
    const api = createRecordsApi(tenant, ['manager'], 'http://api.test', 't');
    const r = await api.query('sessions_count', { by: 'site_id', distinct: 'beneficiary_id', nope: 'x' });
    assert.deepEqual(r.groups, { site_id: { s1: 2 } });
  } finally {
    globalThis.fetch = real;
  }
  assert.deepEqual(sent, ['http://api.test/v1/records/occurrence/count?by=site_id&distinct=beneficiary_id'], 'G-PCA2-7: distinct is sent');
});
