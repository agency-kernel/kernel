// k-ui-refused-read-no-crash: a read refused for load (429) is asked again after its Retry-After, a limited number of
// times, and a refused read is never kept as an entity's metadata.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRecordsApi, fetchRetrying, READ_RETRIES, READ_RETRY_MAX_MS, retryAfterMs, routeTransport } from '@s4/runtime';

const busy = (after?: string) => new Response('{"code":"limits.rate","params":{}}', { status: 429, headers: after === undefined ? {} : { 'retry-after': after } });
const ok = (body: unknown) => new Response(JSON.stringify(body), { status: 200, headers: { 'content-type': 'application/json' } });

test('REFUSED READ: RETRY-AFTER IS READ IN SECONDS OR AS A DATE, BOUNDED', () => {
  assert.equal(retryAfterMs(busy('2')), 2000);
  assert.equal(retryAfterMs(busy('0')), 0);
  assert.equal(retryAfterMs(busy()), 1000);
  assert.equal(retryAfterMs(busy('3600')), READ_RETRY_MAX_MS);
  const now = Date.parse('2026-12-25T08:00:00Z');
  assert.equal(retryAfterMs(busy('Fri, 25 Dec 2026 08:00:03 GMT'), now), 3000);
});

test('REFUSED READ: A 429 IS ASKED AGAIN AFTER ITS WAIT', async () => {
  const answers = [busy('2'), busy('1'), ok({ fine: true })];
  const waits: number[] = [];
  const r = await fetchRetrying('http://api.test/v1/records/learner', {}, { fetch: (async () => answers.shift()!) as any, sleep: async (ms) => void waits.push(ms) });
  assert.equal(r.status, 200);
  assert.deepEqual(waits, [2000, 1000]);
});

test('REFUSED READ: ASKED A LIMITED NUMBER OF TIMES', async () => {
  let sent = 0;
  const r = await fetchRetrying('http://api.test/v1/meta/learner', {}, { fetch: (async () => (sent++, busy('0'))) as any, sleep: async () => {} });
  assert.equal(r.status, 429);
  assert.equal(sent, READ_RETRIES + 1);
});

test('REFUSED READ: A WRITE IS NEVER SENT TWICE', async () => {
  let sent = 0;
  const r = await fetchRetrying('http://api.test/v1/records/learner', { method: 'POST', body: '{}' }, { fetch: (async () => (sent++, busy('0'))) as any, sleep: async () => {} });
  assert.equal(r.status, 429);
  assert.equal(sent, 1);
});

const META = { entity: 'learner', fields: [{ name: 'first_name', label: 'First name', type: 'text', options: [], rules: {} }], states: [] };

test('REFUSED READ: A REFUSED META IS NOT KEPT, THE NEXT ASK READS AGAIN', async () => {
  let refuse = true;
  let sent = 0;
  const api = createRecordsApi({ tenant: 't', commands: [], queries: { 'q.x': { entity: 'learner', fields: ['id'] } } } as any, ['tutor'], 'http://api.test', 'tok', {
    retry: { fetch: (async () => (sent++, refuse ? busy('0') : ok(META))) as any, sleep: async () => {} },
  });
  assert.equal(await api.meta('learner'), null, 'a refused meta reads as none, not as the error answer');
  assert.equal(sent, READ_RETRIES + 1);
  refuse = false;
  const m = await api.meta('learner');
  assert.equal(m?.fields[0].name, 'first_name', 'REFUSED READ: THE META IS READ AGAIN AFTER A REFUSAL');
  await api.meta('learner');
  assert.equal(sent, READ_RETRIES + 2, 'a meta read once is kept');
});

test('REFUSED READ: THE PEOPLE DIRECTORY ASKS A 429 AGAIN', async () => {
  const real = globalThis.fetch;
  let sent = 0;
  globalThis.fetch = (async () => (sent++ === 0 ? busy('0') : ok({ items: [], total: 0 }))) as any;
  try {
    const page = await routeTransport('http://api.test', 'tok', { entity: 'tutor' }).catch((e) => `refused: ${e.message}`);
    assert.deepEqual(page, { items: [], total: 0 }, 'REFUSED READ: THE DIRECTORY IS READ AFTER A 429');
    assert.equal(sent, 2);
  } finally {
    globalThis.fetch = real;
  }
});
