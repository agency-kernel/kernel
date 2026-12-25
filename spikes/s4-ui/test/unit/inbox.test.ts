// The inbox block (G34): props, the catalogue cases, a role that may not read the inbox query gets no block, the
// records API's requests to the kernel's read model, and the mock API's marks.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { compileScreen } from '@s4/compiler';
import { BLOCK_PROPS, INBOX_MAX_ITEMS } from '@s4/schema';
import { createMockApi, createRecordsApi, type InboxMessage } from '@s4/runtime';
import { countLabel, inboxMax, INBOX_DEFAULT_MAX, messageText, shownMessages, unreadCount, withMark } from '../../web/src/blocks/inbox/logic.ts';
import { bundleFor, core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const web = core.clients.find((c) => c.id === 'web-1')!;
const msg = (id: string, read: boolean, template = 'message.x', params: Record<string, string> = {}): InboxMessage => ({ id, entity: 'occurrence', record_id: `r${id}`, template, params, sent_at: '2026-12-01T08:00:00Z', read_at: read ? '2026-12-01T09:00:00Z' : null, read });

test('props: a query is required; max is 1 to 50; nothing else is taken', () => {
  const P = BLOCK_PROPS['inbox@1'];
  assert.equal(INBOX_MAX_ITEMS, 50);
  assert.ok(P.safeParse({ query: 'q.inbox' }).success);
  assert.ok(P.safeParse({ query: 'q.inbox', title: { t: 'x' }, unread_only: true, max: 50 }).success);
  assert.equal(P.safeParse({}).success, false);
  assert.equal(P.safeParse({ query: 'q.inbox', max: 0 }).success, false);
  assert.equal(P.safeParse({ query: 'q.inbox', max: 51 }).success, false);
  assert.equal(P.safeParse({ query: 'q.inbox', colour: 'red' }).success, false);
});

test('how many show, the text in the reader\'s language, the unread count and badge, a mark', () => {
  assert.equal(inboxMax(undefined), INBOX_DEFAULT_MAX);
  assert.equal(inboxMax(3), 3);
  assert.equal(inboxMax(500), INBOX_MAX_ITEMS);
  assert.equal(inboxMax(2.5), INBOX_DEFAULT_MAX);
  const items = [msg('a', false, 'message.hi', { who: 'Sam' }), msg('b', true), msg('c', false)];
  assert.deepEqual(shownMessages(items, 2).map((m) => m.id), ['a', 'b']);
  const strings: Record<string, string> = { 'message.hi': 'Hello {who}', 'inbox.message': 'A message' };
  assert.equal(messageText(items[0], (k) => strings[k]), 'Hello Sam');
  assert.equal(messageText(items[1], (k) => strings[k]), 'A message', 'no text for its template: the generic message, never the key');
  assert.equal(messageText({ ...items[0], text: 'Hey {who}' }, (k) => strings[k]), 'Hey {who}', 'the agency\'s own words, as sent: finished, so not filled again');
  assert.equal(unreadCount(items), 2);
  assert.equal(countLabel(0), '');
  assert.equal(countLabel(99), '99');
  assert.equal(countLabel(100), '99+');
  assert.equal(countLabel(3, true), '3+', 'older messages not read here: a lower bound, never shown as the total');
  assert.equal(countLabel(100, true), '99+');
  assert.equal(countLabel(0, true), '', 'no unread one among these: no badge (the count is not claimed)');
  const marked = withMark(items, { ...items[0], read: true, read_at: '2026-12-02T00:00:00Z' });
  assert.equal(marked[0].read, true);
  assert.equal(items[0].read, false, 'not changed in place');
});

test('every inbox catalogue case is valid and lists what it says', () => {
  const doc = parse(readFileSync(join(SPIKE, 'web/src/blocks/inbox/examples.yaml'), 'utf8'));
  assert.ok(doc.cases.length >= 4);
  for (const c of doc.cases) {
    assert.ok(BLOCK_PROPS['inbox@1'].safeParse(c.node.props).success, c.id);
    const shown = shownMessages(c.items, inboxMax(c.node.props.max)).map((m: InboxMessage) => messageText(m, (k) => doc.strings[k]));
    assert.deepEqual(shown, c.shown, c.id);
    assert.equal(countLabel(unreadCount(c.items), c.more === true), c.unread, c.id);
  }
});

test('the block reaches a role that may read the inbox query, with its texts; a role that may not gets no block', () => {
  const ids = (doc: any) => doc.root.children.map((n: any) => n.id);
  const { bundle, errors } = bundleFor('northwind-care');
  assert.deepEqual(errors, []);
  const doc: any = compileScreen(bundle, { roles: ['carer'], size: 'compact', client: web, locale: 'fr', route: 'page.me' }).doc;
  assert.ok(ids(doc).includes('inbox'));
  assert.equal(doc.strings['inbox.mark_unread'], 'Marquer comme non lu');
  assert.equal(doc.strings['message.visit.cancelled'], '{title} à {starts_at} est annulée');
  const denied = bundleFor('northwind-care', (f: any) => (f.cedar.roles.carer.queries = f.cedar.roles.carer.queries.filter((q: string) => q !== 'q.inbox')));
  assert.deepEqual(denied.errors, []);
  const none: any = compileScreen(denied.bundle, { roles: ['carer'], size: 'compact', client: web, locale: 'en', route: 'page.me' }).doc;
  assert.equal(ids(none).includes('inbox'), false);
  assert.ok(!JSON.stringify(none).includes('q.inbox'));
});

test('records API: reads GET /v1/inbox (?unread=true), marks with POST read/unread, refuses an undeclared or denied query', async () => {
  const calls: { url: string; method: string }[] = [];
  const answer = { items: [{ id: 'm1', entity: 'occurrence', record_id: 'r1', template: 'message.x', params: { n: 2 }, text: 'Two', sent_at: '2026-12-01T08:00:00+00:00', read_at: null, read: false }], more: true };
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    calls.push({ url, method: init?.method ?? 'GET' });
    const body = url.includes('/read') ? { ...answer.items[0], read_at: '2026-12-02T00:00:00+00:00', read: true } : answer;
    return new Response(JSON.stringify(body), { status: 200, headers: { 'content-type': 'application/json' } });
  }) as typeof fetch;
  try {
    const tenant: any = { queries: { 'q.inbox': { entity: 'inbox', kind: 'inbox', fields: [] }, 'q.list': { entity: 'learner', fields: ['id'] } }, cedar: { roles: { a: { queries: ['q.inbox', 'q.list'], commands: [], attributes: { capabilities: [] } }, b: { queries: ['q.list'], commands: [], attributes: { capabilities: [] } } } } };
    const api = createRecordsApi(tenant, ['a'], '', 'tok');
    const r: any = await api.inbox('q.inbox', { unread: true });
    assert.equal(calls[0].url, '/v1/inbox?unread=true');
    assert.equal(r.more, true);
    assert.deepEqual(r.items[0].params, { n: '2' });
    assert.equal(r.items[0].text, 'Two');
    await api.inbox('q.inbox');
    assert.equal(calls[1].url, '/v1/inbox');
    const m: any = await api.markInbox('m 1', true);
    assert.deepEqual(calls[2], { url: '/v1/inbox/m%201/read', method: 'POST' });
    assert.equal(m.item.read, true);
    await api.markInbox('m1', false);
    assert.deepEqual(calls[3], { url: '/v1/inbox/m1/unread', method: 'POST' });
    const n = calls.length;
    assert.equal(((await api.inbox('q.list')) as any).error.code, 'access.query_denied', 'not a query of kind inbox');
    assert.equal(((await createRecordsApi(tenant, ['b'], '', 'tok').inbox('q.inbox')) as any).error.code, 'access.query_denied', 'a role Cedar does not allow');
    assert.equal(calls.length, n, 'a refused read sends nothing');
  } finally {
    globalThis.fetch = realFetch;
  }
});

test('mock API: the inbox rows as messages, a mark kept for the API\'s life, unknown ids not found', async () => {
  const data: any = { tenant: 't', commands: [], cedar: { roles: { a: { queries: ['q.inbox'], commands: [], attributes: { capabilities: [] } }, b: { queries: [], commands: [], attributes: { capabilities: [] } } } }, rows: { 'q.inbox': [{ id: 'm2', template: 'message.x', params: {}, sent_at: '2026-12-02T00:00:00Z', read_at: null }, { id: 'm1', template: 'message.y', params: {}, sent_at: '2026-12-01T00:00:00Z', read_at: '2026-12-01T01:00:00Z' }] } };
  const api = createMockApi(data, ['a']);
  const r: any = await api.inbox('q.inbox');
  assert.deepEqual(r.items.map((m: InboxMessage) => [m.id, m.read]), [['m2', false], ['m1', true]]);
  assert.deepEqual(((await api.inbox('q.inbox', { unread: true })) as any).items.map((m: InboxMessage) => m.id), ['m2']);
  assert.equal(((await api.markInbox('m2', true)) as any).item.read, true);
  assert.equal(((await api.inbox('q.inbox', { unread: true })) as any).items.length, 0);
  assert.equal(((await api.markInbox('nope', true)) as any).error.code, 'record.not_found');
  assert.equal(((await createMockApi(data, ['b']).inbox('q.inbox')) as any).error.code, 'access.query_denied');
});

test('a records tenant declares the inbox query: no entity contract, and nothing else is taken (validator, both ways)', () => {
  const ok = bundleFor('oakridge-tutoring');
  assert.deepEqual(ok.errors, [], 'kind inbox on api: records is served by the inbox read model, not a records list');
  for (const extra of [{ fields: ['id'] }, { args: { sort: 'sent_at' } }, { params: { id: 'string' } }]) {
    const bad = bundleFor('oakridge-tutoring', (f: any) => Object.assign(f.tenant.queries['q.inbox'], extra));
    assert.deepEqual(bad.errors.map((e) => e.code), ['ui.query.unknown_field'], `an inbox query takes no fields, args or params: ${JSON.stringify(extra)}`);
  }
  // any other kind still meets the records-list contract: an `inbox` entity is not a served list
  const list = bundleFor('oakridge-tutoring', (f: any) => delete f.tenant.queries['q.inbox'].kind);
  assert.ok(list.errors.some((e) => e.code === 'ui.query.entity_not_served'));
});

test('on the records tenant the block reaches the tutor\'s home, with the pack\'s message texts; a page shown only for it is not linked', () => {
  const { bundle } = bundleFor('oakridge-tutoring');
  // the tutor's home (sessions; page.learners, the managers' home, is at its query budget)
  for (const [roles, home] of [[['tutor'], 'page.sessions'], [['coordinator'], 'page.sessions']] as const) {
    const doc: any = compileScreen(bundle, { roles: [...roles], size: 'expanded', client: web, locale: 'fr', route: home }).doc;
    assert.ok(JSON.stringify(doc.root).includes('"block":"inbox@1"'), `${roles} ${home}`);
    assert.equal(doc.strings['message.occurrence.cancelled'], '{title} du {starts_at} est annulée');
  }
  // every member reads their own inbox: the block alone does not make a page worth linking (the manager may not read
  // sessions, so page.sessions stays out of reach for them, inbox or not)
  const mgr: any = compileScreen(bundle, { roles: ['manager'], size: 'expanded', client: web, locale: 'en', route: 'page.learners' }).doc;
  assert.ok(!JSON.stringify(mgr.nav).includes('page.sessions'));
});
