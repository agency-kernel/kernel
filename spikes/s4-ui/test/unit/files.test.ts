// ADR 031: a file field's value is shown by its name and size, and its bytes go up, come down and go away through
// /v1/files/{entity}/{id}/{field} with the caller's token: an id or a field name never adds a path segment, and the
// name travels in the query, encoded.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRecordsApi, fileOf, fileSize, fileText, exportName } from '@s4/runtime';
import { display } from '../../native/src/blocks/records/logic.ts';

const tenant = { tenant: 't', commands: [], queries: {} } as any;

test('a file value reads as its name and size; anything else as none', () => {
  const v = { name: 'agreement.pdf', type: 'pdf', size: 2048, sha256: 'ab' };
  assert.equal(fileText(v, 'en'), 'agreement.pdf · 2 KB');
  assert.equal(fileText({ ...v, size: 1536 * 1024 }, 'fr'), 'agreement.pdf · 1,5 MB');
  assert.equal(fileSize(900, 'en'), '900 B');
  for (const x of [null, undefined, 'a.pdf', 3, {}, { name: 'a.pdf' }]) assert.equal(fileOf(x), null, JSON.stringify(x));
});

test('ADR 031: put, get and delete reach the file route with the token, every part encoded', async () => {
  const real = globalThis.fetch;
  const sent: { url: string; method: string; auth: string | null; body: unknown }[] = [];
  const meta = { name: 'a b.pdf', type: 'pdf', size: 3, sha256: 'cd' };
  globalThis.fetch = (async (u: string, init: RequestInit = {}) => {
    const h = new Headers(init.headers);
    sent.push({ url: String(u), method: init.method ?? 'GET', auth: h.get('authorization'), body: init.body });
    if (init.method === 'PUT') return new Response(JSON.stringify(meta));
    if (init.method === 'DELETE') return new Response(null, { status: 204 });
    return String(u).includes('missing') ? new Response(JSON.stringify({ code: 'record.not_found', params: {} }), { status: 404 }) : new Response('%PDF');
  }) as any;
  try {
    const api = createRecordsApi(tenant, ['manager'], 'http://api.test', 'tok');
    const bytes = new Blob(['%PDF']);
    const up = await api.putFile('partner', 'p/1', 'agreement', bytes, 'a b.pdf');
    assert.deepEqual(up, { ok: true, file: meta });
    const down = await api.getFile('partner', 'p/1', 'agreement');
    assert.ok(down.ok && (await down.blob.text()) === '%PDF');
    assert.deepEqual(await api.getFile('partner', 'missing', 'agreement'), { ok: false, error: { code: 'record.not_found', params: {} } });
    assert.deepEqual(await api.deleteFile('partner', 'p/1', 'agreement'), { ok: true });
    assert.equal(sent[0].body, bytes, 'the bytes are sent as they are');
  } finally {
    globalThis.fetch = real;
  }
  assert.deepEqual(
    sent.map((s) => [s.method, s.url, s.auth]),
    [
      ['PUT', 'http://api.test/v1/files/partner/p%2F1/agreement?name=a%20b.pdf', 'Bearer tok'],
      ['GET', 'http://api.test/v1/files/partner/p%2F1/agreement', 'Bearer tok'],
      ['GET', 'http://api.test/v1/files/partner/missing/agreement', 'Bearer tok'],
      ['DELETE', 'http://api.test/v1/files/partner/p%2F1/agreement', 'Bearer tok'],
    ],
  );
});

test('ADR 031: the file calls send the headers every other call sends (the tenant, the token)', async () => {
  // A tenant the provider signs in at (kernel_tenant): every call names it, so a file call that builds its own
  // headers would lose it.
  const tenant = { tenant: 't', kernel_tenant: '00000000-0000-7000-8000-000000000001', commands: [], queries: {} } as any;
  const real = globalThis.fetch;
  const seen: Record<string, string>[] = [];
  globalThis.fetch = (async (_u: string, init: RequestInit = {}) => {
    seen.push(Object.fromEntries(new Headers(init.headers).entries()));
    return new Response(JSON.stringify({ name: 'a.pdf', type: 'pdf', size: 1, sha256: 'x', fields: [] }));
  }) as any;
  try {
    const api = createRecordsApi(tenant, ['manager'], 'http://api.test', 'tok');
    await api.meta('partner');
    await api.putFile('partner', 'p1', 'agreement', new Blob(['%PDF']), 'a.pdf');
    await api.getFile('partner', 'p1', 'agreement');
    await api.deleteFile('partner', 'p1', 'agreement');
  } finally {
    globalThis.fetch = real;
  }
  const [base, ...files] = seen;
  const { 'content-type': _, ...common } = base;
  for (const h of files) for (const [k, v] of Object.entries(common)) assert.equal(h[k], v, `ADR 031: a file call lacks the ${k} every call sends`);
  assert.equal(files[0]['content-type'], 'application/octet-stream', 'the bytes go up as bytes');
});

test('ADR 031: a list cell or field shows a file by its name and size (native display)', () => {
  const meta = { entity: 'partner', fields: [{ name: 'agreement', type: 'file', options: [], rules: {} }], states: [], status_field: null } as any;
  assert.equal(display(meta, 'agreement', { name: 'a.pdf', type: 'pdf', size: 2048, sha256: 'x' }, undefined, 'en'), 'a.pdf · 2 KB', 'ADR 031: FILE CELL TEXT');
});

test('ADR 031: a download is written to the cache under its own name, never outside it (native cacheName)', async () => {
  const { cacheName } = await import('../../native/src/blocks/records/logic.ts');
  assert.equal(cacheName('agreement.pdf'), 'agreement.pdf');
  assert.equal(cacheName('../../etc/passwd'), '__.._etc_passwd', 'ADR 031: NO PATH OUT OF THE CACHE');
  assert.equal(cacheName('a\\b/c\u0000d.pdf'), 'a_b_c_d.pdf');
  assert.equal(cacheName('.hidden'), '_hidden');
  assert.equal(cacheName('   '), 'file');
});

test('an exported list is named after its title, its tab and the day, with no character a file system refuses', () => {
  const now = new Date(2027, 0, 4, 23, 30);
  assert.equal(exportName('Learners', 'Active', now), 'Learners - Active - 2027-01-04.csv');
  assert.equal(exportName('Learners', undefined, now), 'Learners - 2027-01-04.csv');
  assert.equal(exportName('Pairs: 2026/2027', '../on "hold"', now), 'Pairs- 2026-2027 - ..-on -hold- - 2027-01-04.csv');
});
