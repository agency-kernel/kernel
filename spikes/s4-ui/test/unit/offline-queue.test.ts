// k-offline-queue part 2: every write carries a replay key; a write of an offline form that meets no network waits
// in its account's store, keeps its key, and is sent later in order, once; a refusal is dropped and explained and the
// rest go on; a write the server may have kept is never sent again past the key's window; sign-out empties it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  createOutbox,
  createRecordsApi,
  forgetOffline,
  indexedDbStore,
  memoryStore,
  offlineSettingsOf,
  outboxName,
  replayKey,
  setActiveOutbox,
  type OfflineSettings,
  type OutboxStore,
  type Flushed,
  type Sender,
} from '@s4/runtime';
import { IDBFactory } from 'fake-indexeddb';
import { signOut } from '@s4/runtime/host';

const SET: OfflineSettings = { forms: ['participation', 'session_feedback'], keep_days: 3, queue_max: 2, replay_window_minutes: 60 };
/** A kept write's answer without its key (a new one each run). */
const sansKey = ({ key: _k, ...r }: Record<string, unknown>) => r;
const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });

test('OFFLINE: EVERY WRITE CARRIES A KEY, A PREVIEW NONE', async () => {
  const seen: (string | null)[] = [];
  const api = createRecordsApi({ tenant: 't', commands: [], queries: {} } as any, ['tutor'], 'http://api.test', 'tok', {
    retry: {
      fetch: (async (u: string, i: RequestInit) => (
        seen.push(new Headers(i.headers).get('idempotency-key')),
        json(201, u.includes('dry_run') ? { record: { id: 'r1' } } : { id: 'r1' })
      )) as any,
    },
  });
  await api.command('session_feedback.create', {}, { comment: 'a' });
  await api.command('session_feedback.create', {}, { comment: 'a' });
  await api.command('participation.update', { id: 'p1' }, { present: true }, { key: 'mine' });
  await api.command('session_feedback.create', {}, { comment: 'a' }, { dryRun: true });
  assert.ok(seen[0] && seen[1], 'OFFLINE: A WRITE WITHOUT A KEY');
  assert.notEqual(seen[0], seen[1], 'OFFLINE: TWO WRITES SHARE A KEY');
  assert.deepEqual(seen.slice(2), ['mine', null], 'the key asked for, and none on a preview');
  const r = await createRecordsApi({ tenant: 't', commands: [], queries: {} } as any, [], 'http://api.test', 'tok', {
    retry: { fetch: (async () => json(503, { code: 'internal.error', params: {} })) as any },
  }).command('participation.update', { id: 'p1' }, {});
  assert.equal(r.status, 503, 'a refusal carries its status');
});

test('OFFLINE: A KEY WITHOUT randomUUID IS STILL A RANDOM UUID', () => {
  const k = replayKey({ getRandomValues: <T extends ArrayBufferView | null>(a: T) => (new Uint8Array((a as any).buffer).fill(0xff), a) } as any);
  assert.match(k, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
});

test('OFFLINE: SETTINGS ARE READ OR NONE', () => {
  assert.deepEqual(offlineSettingsOf({ ...SET }), SET);
  assert.equal(offlineSettingsOf({ forms: 'participation', keep_days: 3, queue_max: 2, replay_window_minutes: 60 }), null);
  assert.equal(offlineSettingsOf(null), null);
});

/** A server that answers what the test says, and remembers each write's key. */
function server() {
  const s = { net: true, status: 200, keys: [] as string[], written: new Set<string>() };
  const send: Sender = async (command, _a, _b, { key }) => {
    s.keys.push(key);
    if (!s.net) throw new TypeError('Failed to fetch');
    if (s.status >= 400) return { ok: false, status: s.status, error: { code: s.status >= 500 ? 'internal.error' : 'record.stale', params: { command } } };
    s.written.add(key);
    return { ok: true, record: { id: key } };
  };
  return { s, send };
}
let n = 0;
const newKey = () => `k${++n}`;

test('OFFLINE: A WRITE WITHOUT NETWORK WAITS, AND IS SENT ONCE WITH ITS KEY', async () => {
  const { s, send } = server();
  let clock = 0;
  const box = createOutbox(send, memoryStore(), SET, { newKey, now: () => clock });
  s.net = false;
  const first = await box.write('participation.update', { id: 'p1' }, { present: true }).catch((e) => e);
  assert.deepEqual(sansKey(first), { ok: false, waiting: true }, 'OFFLINE: A WRITE WITHOUT NETWORK IS LOST');
  clock = 1;
  await box.write('session_feedback.create', {}, { comment: 'b' });
  assert.equal(await box.waiting(), 2);
  s.net = true;
  await box.flush();
  assert.equal(s.written.size, 2, 'both waiting writes are written');
  assert.equal(new Set(s.keys).size, 2, 'OFFLINE: A RESENT WRITE TAKES A NEW KEY');
  assert.equal(await box.waiting(), 0, 'OFFLINE: A SENT WRITE STILL WAITS');
});

test('OFFLINE: A WRITE OF ANOTHER FORM NEVER WAITS', async () => {
  const { s, send } = server();
  const box = createOutbox(send, memoryStore(), SET, { newKey });
  s.net = false;
  await assert.rejects(box.write('report.sign', { id: 'r' }), TypeError, 'OFFLINE: A FORM THE AGENCY DID NOT LIST WAITS');
  await assert.rejects(
    createOutbox(send, memoryStore(), null, { newKey }).write('participation.update', { id: 'p' }),
    TypeError,
    'no settings read: nothing waits',
  );
});

test('OFFLINE: WRITES ARE SENT IN THE ORDER WRITTEN, A REFUSAL IS EXPLAINED AND THE REST GO ON', async () => {
  const { send } = server();
  const store = memoryStore();
  let clock = 0;
  const off: Sender = async () => {
    throw new TypeError('offline');
  };
  const writer = createOutbox(off, store, { ...SET, queue_max: 5 }, { newKey, now: () => clock });
  for (const id of ['a', 'b', 'c']) (await writer.write('participation.update', { id }, {}), clock++);
  const order: string[] = [];
  const refuseB: Sender = async (c, a, b, k) => (
    order.push(a.id),
    a.id === 'b' ? { ok: false, status: 409, error: { code: 'record.stale', params: {} } } : send(c, a, b, k)
  );
  const box = createOutbox(refuseB, store, { ...SET, queue_max: 5 }, { newKey, now: () => clock });
  const g = await box.flush();
  assert.deepEqual([g.sent, g.refused.map((r) => [r.write.args.id, r.error.code])], [2, [['b', 'record.stale']]], 'OFFLINE: A REFUSED WRITE BLOCKS THE REST');
  assert.deepEqual(order, ['a', 'b', 'c'], 'OFFLINE: WAITING WRITES SENT OUT OF ORDER');
  assert.equal(await box.waiting(), 0, 'a refused write is dropped, not tried forever');
});

test('OFFLINE: NO NETWORK AGAIN KEEPS THE WRITE AND THE ONES BEHIND IT', async () => {
  const store = memoryStore();
  let clock = 0;
  const off: Sender = async () => {
    throw new TypeError('offline');
  };
  const w = createOutbox(off, store, SET, { newKey, now: () => clock });
  await w.write('participation.update', { id: 'a' }, {});
  await w.write('participation.update', { id: 'b' }, {});
  const sent: string[] = [];
  const busy: Sender = async (_c, a) => (sent.push(a.id), { ok: false, status: 503, error: { code: 'internal.error', params: {} } });
  const f = await createOutbox(busy, store, SET, { newKey, now: () => clock }).flush();
  assert.deepEqual([sent, f.left, f.sent], [['a'], 2, 0], 'OFFLINE: AN UNANSWERED WRITE IS DROPPED OR PASSED');
  assert.equal((await store.all()).length, 2);
});

test('OFFLINE: A PHONE THAT KNOWS IT IS OFFLINE SENDS NOTHING', async () => {
  const { s, send } = server();
  const box = createOutbox(send, memoryStore(), SET, { newKey, networked: () => false });
  assert.deepEqual(sansKey(await box.write('participation.update', { id: 'a' }, {})), { ok: false, waiting: true });
  assert.deepEqual(await box.flush(), { sent: 0, refused: [], answered: [], left: 1 });
  assert.deepEqual(s.keys, [], 'OFFLINE: SENT WHILE KNOWN OFFLINE');
});

test('OFFLINE: A WRITE THE SERVER MAY HAVE KEPT IS NOT SENT AGAIN PAST ITS KEY', async () => {
  const store = memoryStore();
  let clock = 0;
  const lost: Sender = async () => {
    throw new TypeError('answer lost');
  };
  await createOutbox(lost, store, SET, { newKey, now: () => clock }).write('participation.update', { id: 'a' }, {});
  const { s, send } = server();
  clock = 61 * 60_000;
  const f = await createOutbox(send, store, SET, { newKey, now: () => clock }).flush();
  assert.deepEqual(s.keys, [], 'OFFLINE: RESENT AFTER THE SERVER FORGOT ITS KEY');
  assert.deepEqual(
    f.refused.map((r) => r.error.code),
    ['offline.unsure'],
  );
  // one that never left (known offline) waits its days, whatever the key's window
  const kept = memoryStore();
  await createOutbox(send, kept, SET, { newKey, now: () => 0, networked: () => false }).write('participation.update', { id: 'b' }, {});
  const g = await createOutbox(send, kept, SET, { newKey, now: () => 2 * 86_400_000 }).flush();
  assert.equal(g.sent, 1, 'a write that never reached the server is sent');
  const h = memoryStore();
  await createOutbox(send, h, SET, { newKey, now: () => 0, networked: () => false }).write('participation.update', { id: 'c' }, {});
  const e = await createOutbox(send, h, SET, { newKey, now: () => 4 * 86_400_000 }).flush();
  assert.deepEqual(
    e.refused.map((r) => r.error.code),
    ['offline.expired'],
    'OFFLINE: A WRITE OLDER THAN THE AGENCY ALLOWS IS SENT',
  );
});

test('OFFLINE: AT MOST queue_max WRITES WAIT', async () => {
  const off: Sender = async () => {
    throw new TypeError('offline');
  };
  const box = createOutbox(off, memoryStore(), SET, { newKey });
  await box.write('participation.update', { id: 'a' }, {});
  await box.write('participation.update', { id: 'b' }, {});
  const r = await box.write('participation.update', { id: 'c' }, {});
  assert.equal(r.error?.code, 'offline.queue_full', 'OFFLINE: MORE WRITES WAIT THAN THE AGENCY ALLOWS');
  assert.equal(await box.waiting(), 2);
});

test("OFFLINE: SIGN-OUT EMPTIES THE ACCOUNT'S WAITING WRITES", async () => {
  const off: Sender = async () => {
    throw new TypeError('offline');
  };
  const store = memoryStore();
  const box = createOutbox(off, store, SET, { newKey });
  await box.write('participation.update', { id: 'a' }, {});
  setActiveOutbox(box);
  signOut({ sessionStorage: { removeItem: () => undefined }, location: { pathname: '/', assign: () => undefined } });
  await new Promise((ok) => setTimeout(ok, 0)); // the store is emptied without waiting for the page to leave
  assert.equal((await store.all()).length, 0, "OFFLINE: A SIGNED-OUT PERSON'S WRITES STAY ON THE PHONE");
});

// Pre-review (kmob/offline-queue-2): each case below once lost or doubled a write, or kept one after sign-out.
const M = 60_000;
const offline: Sender = async () => {
  throw new TypeError('offline');
};
/** A sender that holds its answer until the test lets it go (`release(ok)`), to act while it is in flight. */
function held() {
  let release!: (ok: boolean) => void;
  const send: Sender = () => new Promise((ok, no) => (release = (yes) => (yes ? ok({ ok: true }) : no(new TypeError('lost')))));
  return { send, release: (ok: boolean) => release(ok) };
}

test('OFFLINE: A FAILED RESEND NEVER MOVES THE KEY WINDOW', async () => {
  const store = memoryStore();
  let clock = 0;
  // the first send reached the server at 0 and its answer was lost; a resend at 50 meets no network
  await createOutbox(offline, store, SET, { newKey, now: () => clock }).write('participation.update', { id: 'a' }, {});
  clock = 50 * M;
  await createOutbox(offline, store, SET, { newKey, now: () => clock }).flush();
  const { s, send } = server();
  clock = 100 * M;
  const f = await createOutbox(send, store, SET, { newKey, now: () => clock }).flush();
  assert.deepEqual(s.keys, [], 'OFFLINE: RESENT PAST THE WINDOW OF ITS FIRST SEND');
  assert.deepEqual(
    f.refused.map((r) => r.error.code),
    ['offline.unsure'],
  );
});

for (const [status, code] of [
  [429, 'edge.rate_limited'],
  [401, 'auth.unauthenticated'],
  [408, 'edge.timeout'],
] as const) {
  test(`OFFLINE: A ${status} DECIDES NOTHING ABOUT THE WRITE: IT WAITS WITH THOSE BEHIND IT`, async () => {
    const store = memoryStore();
    const w = createOutbox(offline, store, SET, { newKey, networked: () => false });
    await w.write('participation.update', { id: 'a' }, {});
    await w.write('participation.update', { id: 'b' }, {});
    const answer: Sender = async () => ({ ok: false, status, error: { code, params: {} } });
    const f = await createOutbox(answer, store, SET, { newKey }).flush();
    assert.deepEqual([f.refused.length, f.left], [0, 2], `OFFLINE: A ${status} DROPS A WAITING WRITE`);
    const now = await createOutbox(answer, memoryStore(), SET, { newKey }).write('participation.update', { id: 'c' }, {});
    assert.deepEqual(sansKey(now), { ok: false, waiting: true }, `OFFLINE: A ${status} ON THE FIRST SEND LOSES THE WRITE`);
  });
}

test('OFFLINE: A FULL QUEUE AGAINST THE WRITE BURST LOSES NOTHING', async () => {
  const store = memoryStore();
  const S = { ...SET, queue_max: 50 };
  const w = createOutbox(offline, store, S, { newKey, networked: () => false });
  for (let i = 0; i < 50; i++) await w.write('participation.update', { id: `r${i}` }, {});
  let burst = 20;
  const edge: Sender = async () => (burst-- > 0 ? { ok: true } : { ok: false, status: 429, error: { code: 'edge.rate_limited', params: {} } });
  const f = await createOutbox(edge, store, S, { newKey }).flush();
  assert.deepEqual([f.sent, f.refused.length, f.left], [20, 0, 30], 'OFFLINE: WRITES PAST THE BURST ARE DROPPED');
});

test('OFFLINE: SIGN-OUT DURING A SEND KEEPS NOTHING', async () => {
  const store = memoryStore();
  await createOutbox(offline, store, SET, { newKey }).write('participation.update', { id: 'a' }, {});
  const h = held();
  const box = createOutbox(h.send, store, SET, { newKey });
  setActiveOutbox(box);
  const sending = box.flush();
  await new Promise((ok) => setTimeout(ok, 0));
  await forgetOffline();
  h.release(false);
  await sending;
  assert.equal((await store.all()).length, 0, 'OFFLINE: A SEND IN FLIGHT PUTS A SIGNED-OUT WRITE BACK');
});

test('OFFLINE: WITHOUT SETTINGS NOTHING IS SENT OR DROPPED', async () => {
  const store = memoryStore();
  await createOutbox(offline, store, SET, { newKey, now: () => 0, networked: () => false }).write('participation.update', { id: 'a' }, {});
  const { s, send } = server();
  const f = await createOutbox(send, store, null, { newKey, now: () => M }).flush();
  assert.deepEqual([f.refused, f.left, s.keys], [[], 1, []], 'OFFLINE: A WRITE DROPPED BEFORE THE SETTINGS WERE READ');
});

test('OFFLINE: A WRITE NEVER OVERTAKES ONE STILL IN FLIGHT', async () => {
  const order: string[] = [];
  const h = held();
  let tries = 0;
  const send: Sender = (c, a, b, k) => (order.push(a.id), a.id === 'a' && tries++ === 0 ? h.send(c, a, b, k) : Promise.resolve({ ok: true }));
  const box = createOutbox(send, memoryStore(), SET, { newKey });
  const a = box.write('participation.update', { id: 'a' }, {});
  await new Promise((ok) => setTimeout(ok, 0));
  const b = box.write('participation.update', { id: 'b' }, {});
  h.release(false);
  await a;
  await b;
  await box.flush();
  // a's lost first send, a again, then b: each once more than needed would be a write sent twice
  assert.deepEqual(order, ['a', 'a', 'b'], 'OFFLINE: A WRITE IS SENT MORE THAN IT NEEDS');
  assert.deepEqual(order.slice(0, 2), ['a', 'a'], 'OFFLINE: A LATER WRITE IS SENT BEFORE AN EARLIER ONE');
  assert.equal(await box.waiting(), 0);
});

test('OFFLINE: A WRITE WAITS BEHIND THE WRITES ALREADY WAITING', async () => {
  const store = memoryStore();
  await createOutbox(offline, store, SET, { newKey, networked: () => false }).write('participation.update', { id: 'a' }, {});
  const order: string[] = [];
  let first = true;
  // the first send meets no network again: b, written meanwhile, must not go before a
  const send: Sender = async (_c, a) => {
    order.push(a.id);
    if (first) {
      first = false;
      throw new TypeError('offline');
    }
    return { ok: true };
  };
  const box = createOutbox(send, store, SET, { newKey });
  assert.deepEqual(sansKey(await box.write('participation.update', { id: 'b' }, {})), { ok: false, waiting: true }, 'the write waits');
  await box.flush(); // the send the write asked for: a meets no network again, and b waits behind it
  await box.flush();
  assert.deepEqual(order, ['a', 'a', 'b'], 'OFFLINE: A WRITE GOES AHEAD OF WAITING ONES');
});

test('OFFLINE: TWO SENDS AT ONCE SEND EACH WRITE ONCE', async () => {
  const store = memoryStore();
  const w = createOutbox(offline, store, { ...SET, queue_max: 5 }, { newKey, networked: () => false });
  for (const id of ['a', 'b', 'c']) await w.write('participation.update', { id }, {});
  const { s, send } = server();
  const box = createOutbox(send, store, { ...SET, queue_max: 5 }, { newKey });
  await Promise.all([box.flush(), box.flush(), box.flush()]);
  assert.equal(s.keys.length, 3, 'OFFLINE: TWO SENDS AT ONCE SEND A WRITE TWICE');
});

test('OFFLINE: THE ORDER IS THE ORDER WRITTEN, NOT THE CLOCK NOR THE KEY', async () => {
  const m = new Map<string, any>();
  // a store that answers in key order, as IndexedDB does
  const keyOrder: OutboxStore = {
    all: async () => [...m.values()].sort((x, y) => (x.key < y.key ? -1 : 1)),
    put: async (w) => void m.set(w.key, structuredClone(w)),
    remove: async (k) => void m.delete(k),
    clear: async () => m.clear(),
  };
  const keys = ['z', 'a', 'm'];
  let i = 0;
  let clock = 5;
  const w = createOutbox(offline, keyOrder, { ...SET, queue_max: 5 }, { newKey: () => keys[i++], now: () => clock--, networked: () => false });
  for (const id of ['first', 'second', 'third']) await w.write('participation.update', { id }, {});
  const order: string[] = [];
  await createOutbox(async (_c, a) => (order.push(a.id), { ok: true }), keyOrder, SET, { newKey, now: () => 5 }).flush();
  assert.deepEqual(order, ['first', 'second', 'third'], 'OFFLINE: WAITING WRITES LEAVE IN CLOCK OR KEY ORDER');
});

test('OFFLINE: THE PHONE STORE KEEPS WRITES PER ACCOUNT AND SIGN-OUT DELETES IT', async () => {
  const idb = new IDBFactory();
  const mine = indexedDbStore(outboxName('t1', 'p1'), idb);
  const theirs = indexedDbStore(outboxName('t1', 'p2'), idb);
  await createOutbox(offline, mine, SET, { newKey, networked: () => false }).write('participation.update', { id: 'a' }, { present: true });
  assert.deepEqual(
    (await mine.all()).map((w) => [w.args.id, w.body]),
    [['a', { present: true }]],
  );
  assert.deepEqual(await theirs.all(), [], "OFFLINE: ANOTHER ACCOUNT READS A PERSON'S WAITING WRITES");
  // a second page on the same phone reads what the first kept
  assert.equal((await indexedDbStore(outboxName('t1', 'p1'), idb).all()).length, 1);
  await mine.clear();
  assert.ok(!(await idb.databases()).map((d) => d.name).includes(outboxName('t1', 'p1')), 'OFFLINE: ANOTHER PAGE KEEPS A SIGNED-OUT STORE');
  await mine.put({ key: 'late', command: 'participation.update', args: {}, seq: 9, at: 0 });
  const dbs = (await idb.databases()).map((d) => d.name);
  assert.ok(!dbs.includes(outboxName('t1', 'p1')), 'OFFLINE: A WRITE AFTER SIGN-OUT RECREATES THE ACCOUNT STORE');
});

// rev6 round 1 (#417): a key's window starts when a send leaves the phone; refusals are told; a store another page
// emptied keeps nothing; a write the server may hold is never asked to be entered again.
/** A server that writes each key it is sent, and answers only when the test lets it go (or never: a page closed). */
function hanging() {
  const written: string[] = [];
  let answer: (() => void) | null = null;
  const send: Sender = (_c, _a, _b, { key }) => (written.push(key), new Promise((ok) => (answer = () => ok({ ok: true }))));
  return { written, send, answer: () => answer?.() };
}

test('OFFLINE: A PAGE CLOSED DURING A SEND NEVER SENDS IT AGAIN PAST ITS WINDOW', async () => {
  const store = memoryStore();
  let clock = 0;
  await createOutbox(offline, store, SET, { newKey, now: () => clock, networked: () => false }).write('participation.update', { id: 'a' }, {});
  const h = hanging();
  void createOutbox(h.send, store, SET, { newKey, now: () => clock }).flush();
  await new Promise((r) => setTimeout(r, 5));
  // the page closed before the answer; two days later the phone opens again
  clock = 2 * 24 * 60 * M;
  const { s, send } = server();
  const f = await createOutbox(send, store, SET, { newKey, now: () => clock }).flush();
  assert.deepEqual([h.written.length, s.keys.length], [1, 0], 'OFFLINE: A WRITE IN FLIGHT AT CLOSE IS SENT AGAIN PAST ITS WINDOW');
  assert.deepEqual(
    f.refused.map((r) => r.error.code),
    ['offline.unsure'],
  );
});

test('OFFLINE: THE WINDOW STARTS WHEN THE SEND LEAVES, NOT WHEN IT FAILS', async () => {
  const store = memoryStore();
  let clock = 0;
  // the first send leaves at 0, takes 5 minutes and is lost; resent at 61 minutes (window 60)
  const slow: Sender = async () => {
    clock += 5 * M;
    throw new TypeError('lost');
  };
  assert.deepEqual(sansKey(await createOutbox(slow, store, SET, { newKey, now: () => clock }).write('participation.update', { id: 'a' }, {})), {
    ok: false,
    waiting: true,
  });
  clock = 61 * M;
  const { s, send } = server();
  await createOutbox(send, store, SET, { newKey, now: () => clock }).flush();
  assert.deepEqual(s.keys, [], 'OFFLINE: THE WINDOW STARTED WHEN THE SEND FAILED');
});

test('OFFLINE: A PAGE CLOSED DURING THE FIRST SEND KEEPS THE WRITE', async () => {
  const store = memoryStore();
  const h = hanging();
  void createOutbox(h.send, store, SET, { newKey }).write('participation.update', { id: 'a' }, {});
  await new Promise((r) => setTimeout(r, 5));
  assert.equal((await store.all()).length, 1, 'OFFLINE: A WRITE IN ITS FIRST SEND IS NOT KEPT');
  const { s, send } = server();
  const f = await createOutbox(send, store, SET, { newKey }).flush();
  assert.deepEqual([f.sent, s.keys], [1, [h.written[0]]], 'OFFLINE: A KEPT WRITE IS SENT AGAIN WITHOUT ITS KEY');
});

test('OFFLINE: A 429 TAKES BACK THE MOMENT THE SEND LEFT', async () => {
  const store = memoryStore();
  let clock = 0;
  const busy: Sender = async () => ({ ok: false, status: 429, error: { code: 'edge.rate_limited', params: {} } });
  await createOutbox(busy, store, SET, { newKey, now: () => clock }).write('participation.update', { id: 'a' }, {});
  assert.deepEqual(
    (await store.all()).map((w) => w.reached),
    [undefined],
    'OFFLINE: A 429 KEEPS THE WRITE AS IF IT MAY BE WRITTEN',
  );
});

test('OFFLINE: A REFUSAL OF A SEND STARTED BEHIND WAITING WRITES IS TOLD', async () => {
  const store = memoryStore();
  await createOutbox(offline, store, SET, { newKey, networked: () => false }).write('participation.update', { id: 'a' }, {});
  const told: Flushed[] = [];
  const refuse: Sender = async () => ({ ok: false, status: 409, error: { code: 'record.stale', params: {} } });
  const w = createOutbox(refuse, store, { ...SET, queue_max: 5 }, { newKey, onFlushed: (f) => told.push(f) });
  await w.write('participation.update', { id: 'b' }, {});
  await w.flush();
  assert.deepEqual(
    told.flatMap((f) => f.refused.map((r) => r.error.code)),
    ['record.stale', 'record.stale'],
    'OFFLINE: A DROPPED WRITE IS TOLD TO NOBODY',
  );
});

test('OFFLINE: A STORE ANOTHER PAGE EMPTIED KEEPS NOTHING, AND NO WRITE SAYS IT WAITS', async () => {
  const idb = new IDBFactory();
  const name = outboxName('t9', 'p9');
  const mine = indexedDbStore(name, idb);
  await mine.put({ key: 'x', command: 'participation.update', args: {}, seq: 1, at: 0 });
  await indexedDbStore(name, idb).clear();
  await new Promise((r) => setTimeout(r, 5));
  assert.equal(mine.gone?.(), true, 'OFFLINE: A STORE ANOTHER PAGE EMPTIED DOES NOT SAY SO');
  const w = createOutbox(offline, mine, SET, { newKey, networked: () => false });
  await assert.rejects(w.write('participation.update', { id: 'a' }, {}), 'OFFLINE: A WRITE SAYS IT WAITS IN A STORE ANOTHER PAGE EMPTIED');
});

for (const [window, label] of [
  [24 * 60, 'A WINDOW SHORTER THAN keep_days'],
  [7 * 24 * 60, 'A WINDOW LONGER THAN keep_days'],
] as const)
  test(`OFFLINE: A WRITE THE SERVER MAY HOLD IS NEVER ASKED TO BE ENTERED AGAIN (${label})`, async () => {
    const store = memoryStore();
    let clock = 0;
    const S = { ...SET, replay_window_minutes: window };
    await createOutbox(offline, store, S, { newKey, now: () => clock }).write('participation.update', { id: 'a' }, {});
    clock = 4 * 24 * 60 * M;
    const { s, send } = server();
    const f = await createOutbox(send, store, S, { newKey, now: () => clock }).flush();
    assert.deepEqual(
      [s.keys.length, f.refused.map((r) => r.error.code)],
      [0, ['offline.unsure']],
      `OFFLINE: A WRITE THE SERVER MAY HOLD IS CALLED EXPIRED, ${label}`,
    );
  });

test('OFFLINE: SIGN-OUT DURING A SEND ANSWERED 429 KEEPS NOTHING', async () => {
  const store = memoryStore();
  await createOutbox(offline, store, SET, { newKey, networked: () => false }).write('participation.update', { id: 'a' }, {});
  let answer!: () => void;
  const busy: Sender = () => new Promise((ok) => (answer = () => ok({ ok: false, status: 429, error: { code: 'edge.rate_limited', params: {} } })));
  const box = createOutbox(busy, store, SET, { newKey });
  setActiveOutbox(box);
  const sending = box.flush();
  await new Promise((ok) => setTimeout(ok, 0));
  await forgetOffline();
  answer();
  await sending;
  assert.equal((await store.all()).length, 0, 'OFFLINE: A 429 AFTER SIGN-OUT PUTS THE WRITE BACK');
});

// rev6 round 2 (#422): a store the phone refuses (a full disk, a database the browser closed) never stops an online
// write; and an answer stands when the phone cannot forget the write.
/** A store whose calls named in `fails` are refused, as IndexedDB does on a full disk or a closed connection. */
function refusing(fails: ('all' | 'put' | 'remove')[]): OutboxStore {
  const m = memoryStore();
  const no = (name: string) => () => Promise.reject(new DOMException('refused', name));
  return {
    ...m,
    all: fails.includes('all') ? no('InvalidStateError') : m.all,
    put: fails.includes('put') ? no('QuotaExceededError') : m.put,
    remove: fails.includes('remove') ? no('InvalidStateError') : m.remove,
  };
}

for (const [fails, label] of [
  [['put'], 'A FULL STORE'],
  [['all', 'put', 'remove'], 'A CLOSED STORE'],
] as const)
  test(`OFFLINE: ${label} STILL SENDS AN ONLINE WRITE, ONCE`, async () => {
    const { s, send } = server();
    const r = await createOutbox(send, refusing([...fails]), SET, { newKey }).write('participation.update', { id: 'a' }, {});
    assert.deepEqual([r.ok, s.keys.length], [true, 1], `OFFLINE: ${label} STOPS AN ONLINE WRITE`);
  });

test('OFFLINE: A WRITE THE PHONE CANNOT FORGET STILL ANSWERS WHAT THE SERVER SAID', async () => {
  const { s, send } = server();
  const r = await createOutbox(send, refusing(['remove']), SET, { newKey }).write('participation.update', { id: 'a' }, {});
  assert.deepEqual([r.ok, s.written.size], [true, 1], 'OFFLINE: A WRITTEN ROW ANSWERS AS AN ERROR WHEN THE PHONE CANNOT FORGET IT');
});

test('OFFLINE: A STORE THE PHONE REFUSES WITHOUT NETWORK SAYS NOTHING WAITS', async () => {
  const r = createOutbox(offline, refusing(['put']), SET, { newKey, networked: () => false }).write('participation.update', { id: 'a' }, {});
  await assert.rejects(r, 'OFFLINE: A WRITE THE PHONE COULD NOT KEEP SAYS IT WAITS');
});

// rev6 round 3 (#433): a write the phone cannot keep never overtakes the writes waiting before it.
/** A store over `m` whose put is refused once `full()` says so (the disk filled up). */
const filling = (m: OutboxStore, full: () => boolean): OutboxStore => ({
  ...m,
  put: (w) => (full() ? Promise.reject(new DOMException('full', 'QuotaExceededError')) : m.put(w)),
});

test('OFFLINE: A WRITE THE PHONE CANNOT KEEP GOES AFTER THE ONES WAITING, NEVER BEFORE', async () => {
  const m = memoryStore();
  let full = false;
  const store = filling(m, () => full);
  await createOutbox(offline, store, SET, { newKey, networked: () => false }).write('participation.update', { id: 'a' }, { status: 'present' });
  full = true;
  const order: unknown[] = [];
  const send: Sender = async (_c, _a, body) => (order.push(body?.status), { ok: true });
  // the waiting write's own moment cannot be stored either: it may not leave, so the correction is lost as offline
  await assert.rejects(
    createOutbox(send, store, SET, { newKey }).write('participation.update', { id: 'a' }, { status: 'absent' }),
    'OFFLINE: A WRITE THE PHONE COULD NOT KEEP OVERTAKES ONE THAT CANNOT LEAVE',
  );
  assert.deepEqual(order, [], 'OFFLINE: A WAITING WRITE LEFT WITHOUT ITS MOMENT STORED');
});

test('OFFLINE: A WRITE THE PHONE CANNOT KEEP IS SENT ONCE THE WAITING ONES WENT', async () => {
  const m = memoryStore();
  await createOutbox(offline, m, SET, { newKey, networked: () => false }).write('participation.update', { id: 'a' }, { status: 'present' });
  // the disk fills up after the waiting write's moment is stored: only new writes are refused
  const store: OutboxStore = {
    ...m,
    put: (w) => (w.reached !== undefined || w.body?.status === 'present' ? m.put(w) : Promise.reject(new DOMException('full', 'QuotaExceededError'))),
  };
  const order: unknown[] = [];
  const send: Sender = async (_c, _a, body) => (order.push(body?.status), { ok: true });
  const r = await createOutbox(send, store, SET, { newKey }).write('participation.update', { id: 'a' }, { status: 'absent' });
  assert.deepEqual([r.ok, order], [true, ['present', 'absent']], 'OFFLINE: A WRITE THE PHONE COULD NOT KEEP IS SENT BEFORE ONE WAITING');
});

test('OFFLINE: A CORRECTION THE PHONE CANNOT KEEP GOES AFTER THE SAVE IT CORRECTS', async () => {
  const m = memoryStore();
  const first = await createOutbox(offline, m, SET, { newKey, networked: () => false }).write('participation.update', { id: 'a' }, { status: 'present' });
  // the disk fills up: only the moment of the waiting write can still be stored
  const store: OutboxStore = { ...m, put: (w) => (w.reached !== undefined ? m.put(w) : Promise.reject(new DOMException('full', 'QuotaExceededError'))) };
  const order: unknown[] = [];
  const send: Sender = async (_c, _a, body) => (order.push(body?.status), { ok: true });
  await createOutbox(send, store, SET, { newKey }).write('participation.update', { id: 'a' }, { status: 'absent' }, { replaces: first.key });
  assert.deepEqual(order, ['present', 'absent'], 'OFFLINE: A CORRECTION THE PHONE COULD NOT KEEP IS SENT BEFORE THE SAVE IT CORRECTS');
});
