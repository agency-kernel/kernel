// Under the identity provider's sign-in the server takes the agency from `X-Tenant` (a dev token carries its own):
// a tenant file that names its kernel id (`kernel_tenant`) sends it with every call of the records API (lists, the
// entity's meta, the CSV export, the people directory); one that names none sends no such header.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRecordsApi } from '@s4/runtime';
import { Tenant } from '@s4/schema';

const ID = '0b6f3c1e-5d2a-4c8e-9f1a-2e3d4c5b6a70';
const TENANT = {
  tenant: 'agency',
  commands: [],
  queries: {
    'q.learners.list': { entity: 'learner', kind: 'list', fields: ['id'] },
    'q.people': { entity: 'person', kind: 'directory', fields: ['id'] },
  },
};

async function sent(kernel_tenant: string | undefined): Promise<{ url: string; tenant: string | null }[]> {
  const api = createRecordsApi({ ...TENANT, kernel_tenant } as any, ['coordinator'], 'http://api.test', 'reader-token');
  const got: { url: string; tenant: string | null }[] = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string, init: any) => (got.push({ url, tenant: new Headers(init?.headers).get('x-tenant') }), new Response(JSON.stringify({ items: [], total: 0, fields: [] }), { status: 200 }))) as any;
  try {
    await api.query('q.learners.list', {});
    await api.meta('learner');
    await api.query('q.people', {});
  } finally {
    globalThis.fetch = realFetch;
  }
  const csv = api.exportUrl('q.learners.list', {});
  got.push({ url: csv.url, tenant: new Headers(csv.headers).get('x-tenant') });
  return got;
}

test("every records call names the agency's kernel id when the tenant file declares one", async () => {
  const got = await sent(ID);
  const of = (re: RegExp) => got.filter((g) => re.test(g.url)).map((g) => g.tenant);
  assert.deepEqual(of(/\/v1\/records\/learner\?/), [ID], 'the agency on every call: the list');
  assert.deepEqual(of(/\/v1\/records\/person\?/), [ID], 'the people directory names the agency');
  assert.deepEqual(of(/\/v1\/meta\//), [ID], 'the agency on every call: the meta');
  assert.deepEqual(of(/export\.csv/), [ID], 'the agency on every call: the export');
});

test('a tenant file without a kernel id sends no tenant header', async () => {
  assert.deepEqual(new Set((await sent(undefined)).map((g) => g.tenant)), new Set([null]));
});

test('the kernel id is a UUID', () => {
  const base = { format: 'ui/1', tenant: 't', name: 'T', locales: ['en'], roles: ['r'], role_sets: [['r']], clients: { min_version: {} }, queries: {}, commands: [] };
  assert.equal(Tenant.safeParse({ ...base, kernel_tenant: ID }).success, true);
  assert.equal(Tenant.safeParse({ ...base, kernel_tenant: 'agency' }).success, false, 'a slug is refused');
});
