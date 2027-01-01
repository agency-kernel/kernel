// G108 (web part) and #268: a list query's `audience=me` and `audience_mode` reach the server (the blueprint's
// `list.audience`: only the rows meant for the reader), on lists, counts and exports; the live screen changes are
// asked with the app's own targets (its platform, and a mode or programme when it has one), empty ones left out.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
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

async function urls(f: (api: ReturnType<typeof createRecordsApi>) => Promise<unknown>, opts = {}, of = tenant): Promise<string[]> {
  const real = globalThis.fetch;
  const sent: string[] = [];
  globalThis.fetch = (async (u: string) => (sent.push(String(u)), new Response(JSON.stringify({ items: [], total: 0, can: {}, version: 1, nodes: [], labels: {} })))) as any;
  try {
    await f(createRecordsApi(of, ['tutor'], 'http://api.test', 't', opts));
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

test('OLD BROWSER: without URLSearchParams.size the inbox asks for the unread ones, and for those before the last', async () => {
  const inbox = { ...tenant, queries: { 'q.inbox': { entity: 'inbox', kind: 'inbox', fields: [] } } };
  const before = { id: 'm1', sent_at: '2026-12-01T08:00:00Z' };
  const sent = await withoutSize(() => urls((a) => a.inbox('q.inbox', { unread: true, before } as any), {}, inbox));
  assert.deepEqual(sent, ['http://api.test/v1/inbox?unread=true&before=2026-12-01T08%3A00%3A00Z&before_id=m1'], 'OLD BROWSER INBOX KEEPS ITS QUERY');
});

/** The places of `src` that read the `size` of an address's query, by the name it was given. */
function sizes(src: string): string[] {
  const names = [...src.matchAll(/(?:const|let)\s+(\w+)(?::\s*URLSearchParams)?\s*=\s*(?:new URLSearchParams|liveParams)\(/g)].map((m) => m[1]);
  const read = new RegExp(`(?:\\b(?:${['searchParams', ...names].join('|')})|new URLSearchParams\\([^()]*\\))\\.size\\b`);
  return src.split('\n').filter((l) => read.test(l.replace(/\/\/.*$/, '')));
}

test('OLD BROWSER: no source asks a query for its size, which Safari before 17 does not know', () => {
  const found: string[] = [];
  const root = join(import.meta.dirname, '../..');
  for (const dir of ['runtime/src', 'web/src', 'native/src', 'console/src'])
    for (const f of readdirSync(join(root, dir), { recursive: true }) as string[])
      if (/\.tsx?$/.test(f)) for (const l of sizes(readFileSync(join(root, dir, f), 'utf8'))) found.push(`${dir}/${f}: ${l.trim()}`);
  assert.deepEqual(found, [], 'A QUERY IS ASKED FOR ITS SIZE: write String(q)');
  // The scan can fail, and leaves a list's or a set's size alone.
  assert.equal(sizes("const q = new URLSearchParams();\nget(`/x${q.size ? `?${q}` : ''}`)").length, 1);
  assert.equal(sizes('if (new URL(u).searchParams.size) go()').length, 1);
  assert.equal(sizes('const q = new URLSearchParams();\nconst s = new Set();\nif (s.size) go(String(q)); // not q.size').length, 0);
});
