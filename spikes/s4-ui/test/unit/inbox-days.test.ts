// The inbox's days, its older messages and the badge's highest number: which heading a message stands under, what stays
// below a new read, what the kernel is asked for, and the count the agency lets the bell write out.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { BLOCK_PROPS, type DocNavBadge } from '@s4/schema';
import { createMockApi, createRecordsApi, type Inbox, type InboxMessage } from '@s4/runtime';
import { byDay, countLabel, dayGroup, keepOlder } from '../../web/src/blocks/inbox/logic.ts';
import { bellState } from '../../web/src/shell/bell.ts';
import { badgeText } from '../../web/src/shell/nav-badge.ts';
import { core } from './helpers.ts';

const at = (id: string, sent_at: string, read = false): InboxMessage => ({ id, entity: 'occurrence', record_id: `r${id}`, template: 'message.x', params: {}, sent_at, read_at: null, read });
const day = (id: string, d: number) => at(id, `2026-12-${String(d).padStart(2, '0')}T08:00:00Z`);
const ids = (l: readonly InboxMessage[]) => l.map((m) => m.id);

test('group_by_day: optional, yes or no', () => {
  const P = BLOCK_PROPS['inbox@1'];
  assert.ok(P.safeParse({ query: 'q.inbox', group_by_day: true }).success);
  assert.equal(P.safeParse({ query: 'q.inbox', group_by_day: 'week' }).success, false);
});

test('a message stands under today, earlier this week from Monday, or older, on the calendar of the zone', () => {
  // Wednesday 9 December 2026, 23:30 UTC: already Thursday in Paris
  const now = new Date('2026-12-09T23:30:00Z');
  assert.equal(dayGroup('2026-12-09T08:00:00Z', now, 'UTC'), 'today');
  assert.equal(dayGroup('2026-12-09T08:00:00Z', now, 'Europe/Paris'), 'this_week', "the day is the ZONE'S");
  assert.equal(dayGroup('2026-12-07T00:00:00Z', now, 'UTC'), 'this_week', 'MONDAY begins the week');
  assert.equal(dayGroup('2026-12-06T23:59:00Z', now, 'UTC'), 'older', 'the Sunday before');
  assert.equal(dayGroup('2026-12-13T10:00:00Z', new Date('2026-12-14T10:00:00Z'), 'UTC'), 'older', 'on a Monday, yesterday was last week');
  assert.equal(dayGroup(null, now, 'UTC'), 'older');
  assert.deepEqual(
    byDay([day('e', 9), day('d', 9), day('c', 8), day('a', 1)], now, 'UTC').map((g) => [g.group, ids(g.items)]),
    [['today', ['e', 'd']], ['this_week', ['c']], ['older', ['a']]],
    'in their order, under each heading once',
  );
  assert.deepEqual(byDay([day('a', 1)], now, 'UTC').map((g) => g.group), ['older'], 'no heading over nothing');
});

test('a new read keeps the older ones below it, each once', () => {
  const shown = [day('d', 4), day('c', 3), day('b', 2), day('a', 1)];
  assert.deepEqual(ids(keepOlder(shown, [day('e', 5), day('d', 4)], true)), ['e', 'd', 'c', 'b', 'a'], 'the OLDER ones went away');
  assert.deepEqual(ids(keepOlder(shown, [day('g', 7), day('f', 6)], true)), ['g', 'f', 'd', 'c', 'b', 'a'], 'all new: the rest is still older');
  assert.deepEqual(ids(keepOlder(shown, [day('d', 4), day('b', 2)], false)), ['d', 'b'], 'a WHOLE read is all there is');
  assert.deepEqual(ids(keepOlder(null, [day('d', 4)], true)), ['d']);
  assert.deepEqual(ids(keepOlder(shown, [], true)), [], 'none may be read any more');
});

test('the older ones are asked for by the last one shown, and the mock answers alike', async () => {
  const urls: string[] = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string) => {
    urls.push(url);
    return new Response(JSON.stringify({ items: [], more: false, badge_max: 20 }), { status: 200, headers: { 'content-type': 'application/json' } });
  }) as typeof fetch;
  const roles = { a: { queries: ['q.inbox'], commands: [], attributes: { capabilities: [] } } };
  try {
    const tenant: any = { queries: { 'q.inbox': { entity: 'inbox', kind: 'inbox', fields: [] } }, cedar: { roles } };
    const r: any = await createRecordsApi(tenant, ['a'], '', 'tok').inbox('q.inbox', { unread: true, before: at('m 1', '2026-12-01T08:00:00.5+00:00') });
    assert.equal(urls[0], '/v1/inbox?unread=true&before=2026-12-01T08%3A00%3A00.5%2B00%3A00&before_id=m+1');
    assert.equal(r.badge_max, 20);
  } finally {
    globalThis.fetch = realFetch;
  }
  const rows = ['c', 'b', 'a'].map((id, i) => ({ id, template: 'message.x', params: {}, sent_at: `2026-12-0${3 - i}T00:00:00Z`, read_at: null }));
  const mock = createMockApi({ tenant: 't', commands: [], cedar: { roles }, rows: { 'q.inbox': rows } } as any, ['a']);
  assert.deepEqual(ids(((await mock.inbox('q.inbox', { before: day('c', 3) })) as Inbox).items), ['b', 'a']);
  assert.deepEqual(ids(((await mock.inbox('q.inbox')) as Inbox).items), ['c', 'b', 'a']);
});

test("the bell, a navigation item and the block write a count out up to the agency's number", async () => {
  assert.equal(countLabel(20, false, 20), '20');
  assert.equal(countLabel(21, false, 20), '20+');
  assert.equal(countLabel(150, false, 200), '150');
  const inbox = { items: Array.from({ length: 21 }, (_, i) => day(`m${i}`, 1)), more: false, badge_max: 20 };
  assert.equal(bellState(inbox, 'Messages', undefined).badge, '20+', "the BELL reads the agency's number");
  const item = { query: 'q.inbox', count: 'unread' } as DocNavBadge;
  assert.equal(await badgeText({ query: () => ({ total: 0 }), inbox: async () => inbox }, item), '20+', "a NAVIGATION ITEM reads the agency's number");
  assert.equal(bellState({ items: inbox.items, more: false }, 'Messages', undefined).badge, '21', 'none named: 99');
});

test('the words of the headings exist in both languages', () => {
  for (const k of ['today', 'this_week', 'older', 'show_older']) for (const l of ['en', 'fr']) assert.ok((core.i18n as any)[l][`inbox.${k}`], `${l} inbox.${k}`);
});
