// G108 (web part) and #268: a list query's `audience=me` and `audience_mode` reach the server (the blueprint's
// `list.audience`: only the rows meant for the reader), on lists, counts and exports; the live screen changes are
// asked with the app's own targets (its platform, and a mode or programme when it has one), empty ones left out.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRecordsApi, liveParams } from '@s4/runtime';

const tenant = {
  tenant: 't',
  commands: [],
  queries: {
    mine: { entity: 'media_item', kind: 'list', fields: ['id'], args: { audience: 'me', audience_mode: 'remote' } },
    mine_any: { entity: 'media_item', kind: 'list', fields: ['id'], args: { audience: 'me' } },
    mine_count: { entity: 'media_item', kind: 'count', fields: ['count'], args: { audience: 'me' } },
    all: { entity: 'media_item', kind: 'list', fields: ['id'] },
  },
} as any;

async function urls(f: (api: ReturnType<typeof createRecordsApi>) => Promise<unknown>, opts = {}): Promise<string[]> {
  const real = globalThis.fetch;
  const sent: string[] = [];
  globalThis.fetch = (async (u: string) => (sent.push(String(u)), new Response(JSON.stringify({ items: [], total: 0, can: {}, version: 1, nodes: [], labels: {} })))) as any;
  try {
    await f(createRecordsApi(tenant, ['tutor'], 'http://api.test', 't', opts));
  } finally {
    globalThis.fetch = real;
  }
  return sent;
}

test('G108 AUDIENCE: a list asks only the rows meant for the reader, with the mode when the query names one', async () => {
  assert.deepEqual(await urls((a) => a.query('mine')), ['http://api.test/v1/records/media_item?audience=me&audience_mode=remote'], 'AUDIENCE AND MODE REACH THE LIST');
  assert.deepEqual(await urls((a) => a.query('mine_any')), ['http://api.test/v1/records/media_item?audience=me'], 'AUDIENCE ALONE');
  assert.deepEqual(await urls((a) => a.query('mine_count')), ['http://api.test/v1/records/media_item/count?audience=me'], 'AUDIENCE REACHES THE COUNT');
  assert.deepEqual(await urls((a) => a.query('all')), ['http://api.test/v1/records/media_item?'], 'NO AUDIENCE UNLESS THE QUERY ASKS');
});

test('G108 AUDIENCE: an export of such a list keeps it', async () => {
  const api = createRecordsApi(tenant, ['tutor'], 'http://api.test', 't');
  const u = new URL(api.exportUrl('mine', tenant.queries.mine.args).url);
  assert.equal(u.searchParams.get('audience'), 'me', 'AUDIENCE REACHES THE EXPORT');
  assert.equal(u.searchParams.get('audience_mode'), 'remote');
});

test('#268 LIVE TARGETS: the live screen changes are asked with the app platform, mode and programme', async () => {
  assert.equal(String(liveParams({ locale: 'fr', targets: { platform: 'mobile', mode: 'remote' } })), 'locale=fr&platform=mobile&mode=remote', 'LIVE QUERY NAMES THE TARGETS');
  assert.equal(String(liveParams({ targets: { platform: 'web', mode: '', programme: 'mentoring' } })), 'platform=web&programme=mentoring', 'EMPTY TARGETS LEFT OUT');
  assert.equal(String(liveParams({})), '', 'NO TARGETS NO QUERY');
  assert.deepEqual(await urls((a) => a.liveOverlay('media_item'), { targets: { platform: 'web' } }), ['http://api.test/v1/screens/media_item/live?platform=web'], 'LIVE ASKS THE PLATFORM');
  assert.deepEqual(await urls((a) => a.liveOverlay('media_item'), { locale: 'en' }), ['http://api.test/v1/screens/media_item/live?locale=en'], 'LIVE WITHOUT TARGETS AS BEFORE');
});

/** Runs `f` as on a browser whose URLSearchParams has no `size` (Safari before 17, Chrome before 113). */
async function withoutSize<T>(f: () => Promise<T>): Promise<T> {
  const d = Object.getOwnPropertyDescriptor(URLSearchParams.prototype, 'size')!;
  delete (URLSearchParams.prototype as any).size;
  try {
    return await f();
  } finally {
    Object.defineProperty(URLSearchParams.prototype, 'size', d);
  }
}

test('rev7 #291 OLD BROWSER: without URLSearchParams.size the live query keeps its language and targets', async () => {
  const sent = await withoutSize(() => urls((a) => a.liveOverlay('media_item'), { locale: 'fr', targets: { platform: 'mobile' } }));
  assert.deepEqual(sent, ['http://api.test/v1/screens/media_item/live?locale=fr&platform=mobile'], 'OLD BROWSER LIVE KEEPS ITS QUERY');
  assert.ok('size' in URLSearchParams.prototype, 'size is put back');
});

test('rev7 #291 OLD BROWSER: without URLSearchParams.size a settings dry run stays a dry run', async () => {
  const sent = await withoutSize(() => urls((a) => a.patchSettings({ version: 1, values: {} }, { dryRun: true }), { locale: 'fr' }));
  assert.deepEqual(sent, ['http://api.test/v1/settings?dry_run=true&locale=fr'], 'OLD BROWSER DRY RUN STAYS A DRY RUN');
});
