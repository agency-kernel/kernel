// p-access-closed-page: the records api tells the app when the server refuses the person for a closed access
// (403 `identity.access_closed`, k-access-end), and only then; the answer still reaches its caller.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRecordsApi, isAccessClosed } from '@s4/runtime';

const tenant = { tenant: 't', commands: [], queries: { sessions_count: { entity: 'occurrence', kind: 'count', fields: ['count'] } } } as any;
const answer = (status: number, body: unknown) => new Response(typeof body === 'string' ? body : JSON.stringify(body), { status });

test('p-access-closed-page: only a 403 identity.access_closed is a closed access', async () => {
  assert.equal(await isAccessClosed(answer(403, { code: 'identity.access_closed' })), true);
  assert.equal(await isAccessClosed(answer(403, { code: 'auth.forbidden' })), false, 'ANOTHER REFUSAL IS NOT A CLOSED ACCESS');
  assert.equal(await isAccessClosed(answer(401, { code: 'identity.access_closed' })), false, 'ONLY A 403');
  assert.equal(await isAccessClosed(answer(403, 'not json')), false);
  const r = answer(403, { code: 'identity.access_closed' });
  await isAccessClosed(r);
  assert.deepEqual(await r.json(), { code: 'identity.access_closed' }, 'the caller still reads the body');
});

test('p-access-closed-page: the records api calls onAccessClosed on that refusal, and only on it', async () => {
  const real = globalThis.fetch;
  for (const [code, want] of [['identity.access_closed', 1], ['auth.forbidden', 0]] as const) {
    let told = 0;
    globalThis.fetch = (async () => answer(403, { code })) as any;
    try {
      const api = createRecordsApi(tenant, ['tutor'], 'http://api.test', 't', { onAccessClosed: () => (told += 1) });
      await api.query('sessions_count', {}).catch(() => null);
      await new Promise((done) => setTimeout(done, 20));
    } finally {
      globalThis.fetch = real;
    }
    assert.equal(told, want, `${code}: ${want ? 'THE APP IS TOLD' : 'NOT TOLD'}`);
  }
});
