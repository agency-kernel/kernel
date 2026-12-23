// The inbox keeps itself up to date (k-inbox-live): when it reads again, what stays on screen meanwhile, where a message
// opens its record, and "mark all as read".
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { createMockApi, createRecordsApi, type Inbox, type InboxMessage } from '@s4/runtime';
import { followInbox, inboxChanged, REFRESH_DEFAULT, refreshMs } from '../../web/src/blocks/inbox/live.ts';
import { keepOpen, readAll, recordHref } from '../../web/src/blocks/inbox/logic.ts';
import { bundleFor, core } from './helpers.ts';

const web = core.clients.find((c) => c.id === 'web-1')!;
const msg = (id: string, day: number, read = false): InboxMessage => ({ id, entity: 'occurrence', record_id: `r${id}`, template: 'message.x', params: {}, sent_at: `2026-12-0${day}T08:00:00Z`, read_at: null, read });
const page = (seconds?: number): Inbox => ({ items: [], more: false, ...(seconds === undefined ? {} : { refresh_seconds: seconds }) });
const settle = () => new Promise<void>((r) => setImmediate(r));

test('reads again after the seconds the server names; the default without one or after a failed read; never a busy loop', () => {
  assert.equal(refreshMs(page(30)), 30_000);
  assert.equal(refreshMs(page()), REFRESH_DEFAULT * 1000);
  assert.equal(refreshMs({ error: { code: 'access.query_denied', params: {} } }), REFRESH_DEFAULT * 1000);
  assert.equal(refreshMs(null), REFRESH_DEFAULT * 1000);
  assert.equal(refreshMs(page(0)), 1000);
});

test('follows the inbox: on time, when shown again and when a message was marked; not while hidden, nor once stopped', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  let shown = () => {};
  const doc = { hidden: false, addEventListener: (_: string, f: () => void) => void (shown = f), removeEventListener: () => void (shown = () => {}) };
  let reads = 0;
  let fail = false;
  let got = 0;
  const stop = followInbox(async () => { reads += 1; if (fail) throw new Error('offline'); return page(10); }, () => (got += 1), doc);
  await settle();
  assert.deepEqual([reads, got], [1, 1], 'reads at once');
  t.mock.timers.tick(9_999);
  await settle();
  assert.equal(reads, 1);
  t.mock.timers.tick(1);
  await settle();
  assert.equal(reads, 2, 'reads again when the agency says');
  inboxChanged();
  await settle();
  assert.equal(reads, 3, 'a mark elsewhere on the page reads again');
  doc.hidden = true;
  shown();
  t.mock.timers.tick(3_600_000);
  await settle();
  assert.equal(reads, 3, 'a hidden page reads nothing');
  doc.hidden = false;
  shown();
  await settle();
  assert.equal(reads, 4, 'back in front: reads at once');
  fail = true;
  t.mock.timers.tick(10_000);
  await settle();
  assert.deepEqual([reads, got], [5, 4], 'a read that does not reach the server changes nothing on screen');
  fail = false;
  t.mock.timers.tick(REFRESH_DEFAULT * 1000);
  await settle();
  assert.deepEqual([reads, got], [6, 5], 'and is tried again');
  stop();
  inboxChanged();
  t.mock.timers.tick(3_600_000);
  await settle();
  assert.equal(reads, 6, 'stopped');
});

test('an answer overtaken by a later read is dropped', async () => {
  const answers: ((v: Inbox) => void)[] = [];
  const got: number[] = [];
  const stop = followInbox(() => new Promise((r) => answers.push(r)), (r) => got.push((r as Inbox).refresh_seconds!), { hidden: true, addEventListener() {}, removeEventListener() {} });
  inboxChanged();
  answers[1](page(2));
  await settle();
  answers[0](page(1));
  await settle();
  assert.deepEqual(got, [2]);
  stop();
});

test('unread only: the message being read stays in its place, now read, until it is closed', () => {
  const [a, b, c] = [msg('a', 3), msg('b', 2), msg('c', 1)];
  const read = { ...b, read: true };
  assert.deepEqual(keepOpen([a, read, c], [a, c], 'b'), [a, read, c]);
  assert.deepEqual(keepOpen([a, read], [a], 'b'), [a, read], 'the oldest one last');
  assert.deepEqual(keepOpen([a, read, c], [a, c], null), [a, c], 'closed: gone');
  assert.deepEqual(keepOpen(null, [a, c], 'b'), [a, c]);
});

test('a message opens its record on the page the block names for its entity, and has no link without one', () => {
  assert.equal(recordHref(msg('a', 1), [{ entity: 'report', route: 'page.report' }, { entity: 'occurrence', route: 'page.visit', arg: 'visit' }]), '#/page.visit?visit=ra');
  assert.equal(recordHref(msg('a', 1), [{ entity: 'occurrence', route: 'page.visit' }]), '#/page.visit?id=ra');
  assert.equal(recordHref(msg('a', 1), [{ entity: 'report', route: 'page.report' }]), undefined);
  assert.equal(recordHref(msg('a', 1), undefined), undefined);
});

test('the page a message opens is decided per role: an entry whose page this role may not open is not sent', () => {
  const open = (roles: string[]) => {
    const { bundle, errors } = bundleFor('northwind-care', (f: any) => {
      f.pages['page.me'].layout.children.find((n: any) => n.id === 'inbox').props.record_pages.push({ entity: 'plan', route: 'page.planning' });
    });
    assert.deepEqual(errors, []);
    const doc: any = compileScreen(bundle, { roles, size: 'compact', client: web, locale: 'en', route: 'page.me' }).doc;
    return doc.root.children.find((n: any) => n.id === 'inbox').props.record_pages;
  };
  assert.deepEqual(open(['carer']), [{ entity: 'occurrence', route: 'page.visit' }], 'the planning page is not the carer\'s');
  assert.deepEqual(open(['coordinator']).map((o: any) => o.entity), ['occurrence', 'plan']);
});

test('mark all as read: up to the newest shown, again while the kernel stopped at its bound and still marked some', async () => {
  const items = [msg('a', 3), msg('b', 2)];
  const asked: unknown[] = [];
  const answers = [{ marked: 2000, more: true }, { marked: 5, more: false }];
  assert.equal(await readAll(async (until) => (asked.push(until), { ok: true as const, ...answers.shift()! }), items), null);
  assert.deepEqual(asked, [items[0].sent_at, items[0].sent_at]);
  let n = 0;
  assert.equal(await readAll(async () => (n++, { ok: true as const, marked: 0, more: true }), items), null);
  assert.equal(n, 1, 'nothing marked: no endless asking');
  assert.equal(await readAll(async () => ({ ok: false as const, error: 'no' }), items), 'no');
});

test('records API: POST /v1/inbox/read-all with `until`, and the refresh the server names; the mock marks the same way', async () => {
  const calls: any[] = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    calls.push([init?.method ?? 'GET', url, init?.body]);
    return new Response(JSON.stringify(url.endsWith('read-all') ? { marked: 3, more: true } : { items: [], more: false, refresh_seconds: 45 }), { status: 200 });
  }) as typeof fetch;
  try {
    const role = { queries: ['q.inbox'], commands: [], attributes: { capabilities: [] } };
    const api = createRecordsApi({ queries: { 'q.inbox': { entity: 'inbox', kind: 'inbox', fields: [] } }, cedar: { roles: { a: role } } } as any, ['a'], '', 'tok');
    assert.deepEqual(await api.readInbox('2026-12-03T08:00:00Z'), { ok: true, marked: 3, more: true });
    await api.readInbox();
    assert.deepEqual(calls, [['POST', '/v1/inbox/read-all', '{"until":"2026-12-03T08:00:00Z"}'], ['POST', '/v1/inbox/read-all', '{}']]);
    assert.equal(((await api.inbox('q.inbox')) as Inbox).refresh_seconds, 45);
    const mock = createMockApi({ tenant: 't', commands: [], cedar: { roles: { a: role } }, rows: { 'q.inbox': [msg('new', 4), msg('old', 1)] } } as any, ['a']);
    assert.deepEqual(await mock.readInbox('2026-12-03T00:00:00Z'), { ok: true, marked: 1, more: false });
    assert.deepEqual(((await mock.inbox('q.inbox', { unread: true })) as Inbox).items.map((m) => m.id), ['new']);
  } finally {
    globalThis.fetch = realFetch;
  }
});
