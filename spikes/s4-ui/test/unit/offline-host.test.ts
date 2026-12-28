// k-offline-queue part 3: the host puts the account's outbox between the records api and the blocks. A write of an
// offline form kept without network reads as `offline.waiting`; the waiting writes are sent at start and when the
// network comes back, and what that send did is told once; until the settings are read, and for a dry run or a write
// that brings its own key, writes are sent as before; another account's page lets its outbox go.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  createOutbox,
  flushedText,
  forgetOffline,
  indexedDbStore,
  keptOffline,
  keptOptions,
  keptSave,
  memoryStore,
  mergeFlushed,
  outboxApi,
  outboxName,
  sameAsKept,
  sentToastKept,
  SENT_TOAST_KEPT_MS,
  type Flushed,
  type KeptForm,
  type OfflineSettings,
  type RecordsApi,
} from '@s4/runtime';
import { IDBFactory } from 'fake-indexeddb';

const SET: OfflineSettings = { forms: ['session_feedback'], keep_days: 3, queue_max: 5, replay_window_minutes: 60 };

/** A records api whose writes reach a server that is up or not (`net.up`), and whose settings come when released. */
function fakeApi(net: { up: boolean }, settings: OfflineSettings | null | (() => OfflineSettings | null) = SET) {
  const sent: { id: string; body: unknown; key?: string; dryRun?: boolean }[] = [];
  let release!: () => void;
  const read = new Promise<void>((r) => (release = r));
  const api = {
    kind: 'records',
    offline: async () => (await read, typeof settings === 'function' ? settings() : settings),
    command: async (id: string, _args: Record<string, string>, body?: Record<string, unknown>, opts: { dryRun?: boolean; key?: string } = {}) => {
      if (!net.up) throw new TypeError('Failed to fetch');
      sent.push({ id, body, key: opts.key, dryRun: opts.dryRun });
      return { ok: true as const, record: { id: `r${sent.length}` } };
    },
  } as unknown as RecordsApi;
  return { api, sent, release };
}

test('OFFLINE: A FORM SAVED WITHOUT NETWORK WAITS AND IS SENT WHEN THE NETWORK IS BACK', async () => {
  const net = { up: false };
  const { api, sent, release } = fakeApi(net);
  const told: Flushed[] = [];
  const target = new EventTarget();
  const h = outboxApi(api, 't1', 'p1', { idb: new IDBFactory(), target, networked: () => net.up, onFlushed: (f) => told.push(f) });
  release();
  assert.ok(await h.ready, 'OFFLINE: NO OUTBOX WITH SETTINGS AND A STORE');
  const r = await h.api.command('session_feedback.create', {}, { comment: 'a' });
  assert.deepEqual([r.ok, !r.ok && r.error?.code], [false, 'offline.waiting'], 'OFFLINE: A KEPT WRITE DOES NOT SAY IT WAITS');
  assert.ok(keptOffline(r), 'OFFLINE: A FORM DOES NOT TAKE A KEPT WRITE FOR KEPT');
  assert.equal(sent.length, 0);
  await new Promise((r) => setTimeout(r, 30)); // a send asked for meanwhile has found no network
  net.up = true;
  target.dispatchEvent(new Event('online'));
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(sent.length, 1, 'OFFLINE: THE NETWORK CAME BACK AND NOTHING WAS SENT');
  assert.ok(sent[0].key, 'OFFLINE: A WAITING WRITE IS SENT WITHOUT ITS KEY');
  assert.deepEqual(
    told.map((f) => f.sent),
    [1],
    'OFFLINE: WHAT THE SEND DID IS NOT TOLD',
  );
  h.dispose();
  await forgetOffline();
});

test('OFFLINE: WRITES LEFT WAITING BY AN EARLIER PAGE ARE SENT AT START', async () => {
  const idb = new IDBFactory();
  const net = { up: false };
  const first = fakeApi(net);
  const a = outboxApi(first.api, 't1', 'p1', { idb, networked: () => net.up });
  first.release();
  await a.ready;
  await a.api.command('session_feedback.create', {}, { comment: 'a' });
  a.dispose();
  net.up = true;
  const again = fakeApi(net);
  const b = outboxApi(again.api, 't1', 'p1', { idb, networked: () => net.up });
  again.release();
  await b.ready;
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(again.sent.length, 1, 'OFFLINE: A WRITE LEFT WAITING IS NOT SENT AT START');
  assert.deepEqual(await indexedDbStore(outboxName('t1', 'p1'), idb).all(), [], 'OFFLINE: A SENT WRITE STAYS ON THE PHONE');
  b.dispose();
  await forgetOffline();
});

test('OFFLINE: BEFORE THE SETTINGS, A DRY RUN AND A WRITE WITH ITS OWN KEY ARE SENT AS BEFORE', async () => {
  const net = { up: true };
  const { api, sent, release } = fakeApi(net);
  const h = outboxApi(api, 't1', 'p1', { idb: new IDBFactory(), networked: () => net.up });
  await h.api.command('session_feedback.create', {}, { comment: 'before' });
  assert.equal(sent[0].key, undefined, 'OFFLINE: A WRITE WENT THROUGH AN OUTBOX BEFORE ITS SETTINGS');
  release();
  await h.ready;
  await h.api.command('session_feedback.create', {}, { comment: 'x' }, { dryRun: true });
  await h.api.command('session_feedback.create', {}, { comment: 'y' }, { key: 'mine' });
  assert.deepEqual(
    sent.slice(1).map((s) => [s.dryRun ?? false, s.key]),
    [
      [true, undefined],
      [false, 'mine'],
    ],
    'OFFLINE: A DRY RUN OR AN OWN KEY WENT THROUGH THE OUTBOX',
  );
  net.up = false;
  await assert.rejects(h.api.command('session_feedback.create', {}, { comment: 'z' }, { key: 'mine2' }));
  h.dispose();
  await forgetOffline();
});

test('OFFLINE: WITHOUT A STORE OR SETTINGS NOTHING WAITS', async () => {
  const none = fakeApi({ up: true });
  const a = outboxApi(none.api, 't1', 'p1', {});
  none.release();
  assert.equal(await a.ready, null, 'OFFLINE: AN OUTBOX WITHOUT A STORE');
  const bare = fakeApi({ up: true }, null);
  const b = outboxApi(bare.api, 't1', 'p1', { idb: new IDBFactory() });
  bare.release();
  assert.equal(await b.ready, null, 'OFFLINE: AN OUTBOX WITHOUT SETTINGS');
  a.dispose();
  b.dispose();
});

test('OFFLINE: A PAGE THAT IS GONE NO LONGER SENDS, AND LETS ONLY ITS OWN OUTBOX GO', async () => {
  const idb = new IDBFactory();
  const net = { up: false };
  const first = fakeApi(net);
  const target = new EventTarget();
  const a = outboxApi(first.api, 't1', 'p1', { idb, target, networked: () => net.up });
  first.release();
  await a.ready;
  await a.api.command('session_feedback.create', {}, { comment: 'a' });
  const other = fakeApi(net);
  const b = outboxApi(other.api, 't1', 'p2', { idb, networked: () => net.up });
  other.release();
  await b.ready;
  a.dispose();
  net.up = true;
  target.dispatchEvent(new Event('online'));
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(first.sent.length, 0, 'OFFLINE: A PAGE THAT IS GONE STILL SENDS');
  // the second account's page holds the active outbox: a sign-out empties its store, not the first account's
  await b.api.command('session_feedback.create', {}, { comment: 'b' });
  net.up = false;
  await b.api.command('session_feedback.create', {}, { comment: 'c' });
  await forgetOffline();
  assert.equal((await indexedDbStore(outboxName('t1', 'p2'), idb).all()).length, 0, "OFFLINE: SIGN-OUT LEFT THE SIGNED-IN ACCOUNT'S WRITES");
  assert.equal((await indexedDbStore(outboxName('t1', 'p1'), idb).all()).length, 1, 'OFFLINE: A GONE PAGE TOOK THE ACTIVE OUTBOX WITH IT');
  b.dispose();
});

test("OFFLINE: A SIGN-OUT EMPTIES THE ACCOUNT'S WRITES EVEN WHEN ITS SETTINGS COULD NOT BE READ", async () => {
  const idb = new IDBFactory();
  const net = { up: false };
  const first = fakeApi(net);
  const a = outboxApi(first.api, 't1', 'p1', { idb, networked: () => net.up });
  first.release();
  await a.ready;
  await a.api.command('session_feedback.create', {}, { comment: 'a' });
  a.dispose();
  // the app opens again without network: the settings read fails (the records api answers null)
  const again = fakeApi(net, null);
  const b = outboxApi(again.api, 't1', 'p1', { idb, networked: () => net.up });
  again.release();
  assert.equal(await b.ready, null);
  await forgetOffline();
  assert.deepEqual(await indexedDbStore(outboxName('t1', 'p1'), idb).all(), [], 'OFFLINE: SIGN-OUT LEFT WRITES WHOSE SETTINGS WERE NOT READ');
  b.dispose();
});

test('OFFLINE: SETTINGS NOT READ AT START ARE READ WHEN THE NETWORK IS BACK, AND THE WAITING WRITES SENT', async () => {
  const idb = new IDBFactory();
  const net = { up: false };
  const first = fakeApi(net);
  const a = outboxApi(first.api, 't1', 'p1', { idb, networked: () => net.up });
  first.release();
  await a.ready;
  await a.api.command('session_feedback.create', {}, { comment: 'a' });
  a.dispose();
  const target = new EventTarget();
  const again = fakeApi(net, () => (net.up ? SET : null));
  const b = outboxApi(again.api, 't1', 'p1', { idb, target, networked: () => net.up });
  again.release();
  assert.equal(await b.ready, null);
  net.up = true;
  target.dispatchEvent(new Event('online'));
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(again.sent.length, 1, 'OFFLINE: SETTINGS NOT READ AT START ARE NEVER READ AGAIN');
  b.dispose();
  await forgetOffline();
});

test('OFFLINE: A PAGE GONE BEFORE ITS SETTINGS CAME SENDS NOTHING', async () => {
  const idb = new IDBFactory();
  const net = { up: false };
  const first = fakeApi(net);
  const a = outboxApi(first.api, 't1', 'p1', { idb, networked: () => net.up });
  first.release();
  await a.ready;
  await a.api.command('session_feedback.create', {}, { comment: 'a' });
  a.dispose();
  net.up = true;
  const late = fakeApi(net);
  const c = outboxApi(late.api, 't1', 'p1', { idb, networked: () => net.up });
  c.dispose();
  late.release();
  assert.equal(await c.ready, null, 'OFFLINE: A PAGE GONE BEFORE ITS SETTINGS MADE AN OUTBOX');
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(late.sent.length, 0, 'OFFLINE: A PAGE GONE BEFORE ITS SETTINGS SENT');
  await forgetOffline();
});

test('OFFLINE: A SIGN-OUT BEFORE THE SETTINGS CAME LEAVES NO OUTBOX', async () => {
  const net = { up: true };
  const { api, sent, release } = fakeApi(net);
  const h = outboxApi(api, 't1', 'p1', { idb: new IDBFactory(), networked: () => net.up });
  await forgetOffline();
  release();
  assert.equal(await h.ready, null, 'OFFLINE: A SIGNED-OUT ACCOUNT GOT AN OUTBOX');
  await h.api.command('session_feedback.create', {}, { comment: 'a' });
  assert.equal(sent[0].key, undefined);
  h.dispose();
});

test('OFFLINE: ONLY A KEPT WRITE READS AS KEPT ON THIS PHONE', () => {
  assert.equal(keptOffline({ ok: false, error: { code: 'record.stale' } }), false, 'OFFLINE: A REFUSAL READS AS KEPT ON THIS PHONE');
  assert.equal(keptOffline({ ok: true }), false, 'OFFLINE: A WRITE MADE READS AS KEPT ON THIS PHONE');
  assert.equal(keptOffline({ ok: false, error: { code: 'offline.waiting' } }), true);
});

test('OFFLINE: A PAGE GONE DURING A SEND TELLS NOTHING OF IT', async () => {
  const net = { up: false };
  const { api, release } = fakeApi(net);
  let answer!: () => void;
  const slow = {
    ...api,
    command: (...a: Parameters<RecordsApi['command']>) => new Promise<void>((ok) => (answer = ok)).then(() => api.command(...a)),
  } as RecordsApi;
  const told: Flushed[] = [];
  const target = new EventTarget();
  const h = outboxApi(slow, 't1', 'p1', { idb: new IDBFactory(), target, networked: () => net.up, onFlushed: (f) => told.push(f) });
  release();
  await h.ready;
  await h.api.command('session_feedback.create', {}, { comment: 'a' });
  net.up = true;
  target.dispatchEvent(new Event('online'));
  await new Promise((r) => setTimeout(r, 20));
  h.dispose();
  answer();
  await new Promise((r) => setTimeout(r, 20));
  assert.deepEqual(told, [], 'OFFLINE: A PAGE THAT IS GONE IS TOLD WHAT ITS SEND DID');
  await forgetOffline();
});

test('OFFLINE: A SIGN-OUT IN ANOTHER PAGE CLOSES A STORE THIS PAGE HAS NOT WRITTEN TO YET', async () => {
  const idb = new IDBFactory();
  const net = { up: true };
  const { api, release } = fakeApi(net);
  // the server no longer knows the person: every write is refused 401
  const refused = {
    ...api,
    command: async () => ({ ok: false as const, status: 401, error: { code: 'auth.unauthenticated', params: {} } }),
  } as unknown as RecordsApi;
  const h = outboxApi(refused, 't1', 'p1', { idb, target: new EventTarget(), networked: () => net.up });
  await new Promise((r) => setTimeout(r, 20));
  // another page of the account signs out: it deletes the store
  await indexedDbStore(outboxName('t1', 'p1'), idb).clear();
  await new Promise((r) => setTimeout(r, 20));
  release();
  await h.ready;
  const r = await h.api.command('session_feedback.create', {}, { comment: 'a' });
  assert.equal(keptOffline(r), false, 'OFFLINE: A WRITE AFTER ANOTHER PAGE SIGNED OUT SAYS IT IS KEPT');
  const left = await indexedDbStore(outboxName('t1', 'p1'), idb).all();
  assert.equal(left.length, 0, 'OFFLINE: A PAGE THAT NEVER OPENED ITS STORE KEEPS A WRITE AFTER ANOTHER PAGE SIGNED OUT');
  h.dispose();
  await forgetOffline();
});

// rev9 round 1 (#430): what a form does with a save kept on this phone (the forms, web and native, call these).
const PART: OfflineSettings = { forms: ['participation', 'session_feedback'], keep_days: 3, queue_max: 5, replay_window_minutes: 60 };
/** A server that checks versions, as the kernel does: an update must carry the record's version, which it then bumps. */
function versioned(net: { up: boolean }) {
  const rec = { id: 'p1', status: 'absent', version: 1 };
  const sent: Record<string, unknown>[] = [];
  const api = {
    kind: 'records',
    offline: async () => PART,
    command: async (_id: string, _a: Record<string, string>, body: Record<string, unknown> = {}) => {
      if (!net.up) throw new TypeError('Failed to fetch');
      sent.push(body);
      if (body.version !== rec.version) return { ok: false as const, status: 409, error: { code: 'record.stale', params: {} } };
      Object.assign(rec, body, { version: rec.version + 1 });
      return { ok: true as const, record: { ...rec } };
    },
  } as unknown as RecordsApi;
  return { api, rec, sent };
}
/** A form's side of `keptSave`, recording what it was told. */
function form() {
  const said: string[] = [];
  const now = { body: undefined as unknown, retry: () => undefined as void };
  const f: KeptForm & { now: typeof now } = {
    now,
    kept: { current: null },
    gone: () => false,
    body: () => now.body,
    retry: () => now.retry(),
    waiting: (on) => void said.push(on ? 'waits' : 'unsaved'),
    refused: (a) => void said.push(`refused ${!a.ok && a.error?.code}`),
    sent: (a, unchanged) => void said.push(`sent v${a.ok && a.record?.version}${unchanged ? ' saved' : ''}`),
  };
  return { f, said };
}
const save = async (
  h: ReturnType<typeof outboxApi>,
  f: KeptForm & { now: { body: unknown; retry: () => void } },
  body: Record<string, unknown>,
  editedSince = false,
) => {
  f.now.body = body;
  f.now.retry = () => h.api.sendKept();
  if (sameAsKept(f, body)) return 'nothing';
  const r = await h.api.command('participation.update', { id: 'p1' }, body, keptOptions(f));
  return keptSave(h.api, r, body, editedSince, f) ? 'kept' : r.ok ? 'sent' : `refused ${!r.ok && r.error?.code}`;
};

test('OFFLINE: A CORRECTION MADE OFFLINE REPLACES THE KEPT SAVE, AND THE FORM TAKES THE NEW VERSION ONCE SENT', async () => {
  const net = { up: false };
  const { api, rec, sent } = versioned(net);
  const target = new EventTarget();
  const h = outboxApi(api, 't1', 'p1', { idb: new IDBFactory(), target, networked: () => net.up });
  await h.ready;
  const { f, said } = form();
  assert.equal(await save(h, f, { status: 'absent', version: 1 }), 'kept');
  assert.equal(await save(h, f, { status: 'present', version: 1 }), 'kept');
  net.up = true;
  target.dispatchEvent(new Event('online'));
  await new Promise((r) => setTimeout(r, 30));
  assert.deepEqual([sent.length, rec.status], [1, 'present'], 'OFFLINE: A CORRECTION MADE OFFLINE IS DROPPED AND THE WRONG VALUE STANDS');
  if (said.at(-1)?.startsWith('sent'))
    assert.equal(said.at(-1), 'sent v2 saved', 'OFFLINE: A FORM NOTHING WAS EDITED IN SINCE ITS KEPT SAVE IS UNSAVED ONCE SENT');
  assert.deepEqual(said, ['waits', 'waits', 'unsaved', 'sent v2 saved'], 'OFFLINE: A FORM KEEPS THE OLD VERSION AFTER ITS KEPT SAVE IS SENT');
  h.dispose();
  await forgetOffline();
});

test('OFFLINE: SAVE PRESSED AGAIN OFFLINE, NOTHING CHANGED, SENDS NOTHING MORE', async () => {
  const net = { up: false };
  const { api, sent } = versioned(net);
  const target = new EventTarget();
  const h = outboxApi(api, 't1', 'p1', { idb: new IDBFactory(), target, networked: () => net.up });
  await h.ready;
  const { f } = form();
  assert.equal(await save(h, f, { status: 'present', version: 1 }), 'kept');
  assert.equal(await save(h, f, { status: 'present', version: 1 }), 'nothing', 'OFFLINE: A SECOND PRESS OFFLINE KEEPS A SECOND WRITE');
  net.up = true;
  target.dispatchEvent(new Event('online'));
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(sent.length, 1);
  h.dispose();
  await forgetOffline();
});

test('OFFLINE: AN EDIT MADE DURING A SAVE THAT IS KEPT LEAVES THE FORM UNSAVED', async () => {
  const { f, said } = form();
  const kept = { ok: false as const, error: { code: 'offline.waiting', params: { key: 'k1' } } };
  assert.equal(keptSave({ whenSent: () => null }, kept, { name: 'Lee' }, true, f), true);
  assert.deepEqual(said, ['unsaved'], 'OFFLINE: A FORM EDITED DURING ITS KEPT SAVE SAYS IT CAN BE LEFT');
  assert.equal(sameAsKept(f, { name: 'Lee-Marsh' }), false, 'OFFLINE: THE EDIT MADE MEANWHILE IS TAKEN FOR THE KEPT SAVE');
  assert.deepEqual(keptOptions(f), { replaces: 'k1' }, 'OFFLINE: THE NEXT SAVE DOES NOT REPLACE THE KEPT ONE');
});

test('OFFLINE: A KEPT SAVE REFUSED ONCE SENT IS SHOWN BY ITS FORM; AN ANSWERED SAVE FORGETS THE KEPT ONE', async () => {
  const { f, said } = form();
  const kept = { ok: false as const, error: { code: 'offline.waiting', params: { key: 'k1' } } };
  keptSave({ whenSent: async () => ({ ok: false as const, error: { code: 'record.stale', params: {} } }) }, kept, {}, false, f);
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual(said, ['waits', 'unsaved', 'refused record.stale'], 'OFFLINE: A KEPT SAVE REFUSED ONCE SENT IS TOLD TO NOBODY');
  f.kept.current = { key: 'k2', body: '{}' };
  assert.equal(keptSave({ whenSent: () => null }, { ok: true }, {}, false, f), false);
  assert.equal(f.kept.current, null, 'OFFLINE: A FORM STILL REPLACES A SAVE THAT WAS ANSWERED');
});

test('OFFLINE: A KEPT WRITE THAT LEFT THE PHONE IS NEVER REPLACED, NOR SENT AFTER', async () => {
  const store = memoryStore();
  let n = 0;
  const newKey = () => `k${++n}`;
  const first = await createOutbox(async () => ({ ok: true }), store, PART, { newKey, networked: () => false }).write(
    'participation.update',
    { id: 'p1' },
    { status: 'absent' },
  );
  // it leaves, and its answer never comes (the page is closed meanwhile)
  void createOutbox(() => new Promise(() => undefined), store, PART, { newKey }).flush();
  await new Promise((r) => setTimeout(r, 10));
  const box = createOutbox(async () => ({ ok: true }), store, PART, { newKey, networked: () => false });
  const again = await box.write('participation.update', { id: 'p1' }, { status: 'present' }, { replaces: first.key });
  const all = await store.all();
  assert.deepEqual([all.length, all[0].body], [1, { status: 'absent' }], 'OFFLINE: A WRITE THAT MAY BE ON THE SERVER IS REPLACED');
  assert.deepEqual(again, { ok: false, error: { code: 'offline.still_sending', params: {} } }, 'OFFLINE: A SAVE WAITS BEHIND ONE THAT MAY BE ON THE SERVER');
});

test('OFFLINE: EVERY SEND IS TOLD, AND A DROPPED WRITE SAYS WHAT IT WAS', async () => {
  const w = { key: 'k', command: 'participation.update', args: {}, seq: 1, at: 0 };
  const a: Flushed = { sent: 1, refused: [], answered: [], left: 1 };
  const b: Flushed = { sent: 0, refused: [{ write: w, error: { code: 'record.stale', params: {} } }], answered: [], left: 0 };
  const m = mergeFlushed(mergeFlushed(null, a), b);
  assert.deepEqual([m.sent, m.refused.length, m.left], [1, 1, 0], 'OFFLINE: A SEND TOLD BEFORE THE PAGE IS DRAWN IS LOST');
  const s = (k: string) =>
    ({ 'toast.offline_sent': '{count} sent.', 'toast.offline_refused': 'Not sent: {what}. {reason}', 'reason.record.stale': 'Changed meanwhile.' })[k] ?? k;
  const t = await flushedText(
    m,
    s,
    async (c) => (c === 'participation.update' ? 'Attendance' : c),
    (x, p) => x.replace(/\{(\w+)\}/g, (_, k) => p[k] ?? ''),
  );
  assert.equal(t, '1 sent. Not sent: Attendance. Changed meanwhile.', 'OFFLINE: A DROPPED WRITE DOES NOT SAY WHAT IT WAS');
});

test('OFFLINE: A KEPT SAVE THE SERVER REFUSES IS TOLD TO THE FORM THAT KEPT IT', async () => {
  const net = { up: false };
  const { api } = versioned(net);
  const target = new EventTarget();
  const h = outboxApi(api, 't1', 'p1', { idb: new IDBFactory(), target, networked: () => net.up });
  await h.ready;
  const { f, said } = form();
  assert.equal(await save(h, f, { status: 'present', version: 0 }), 'kept');
  net.up = true;
  target.dispatchEvent(new Event('online'));
  await new Promise((r) => setTimeout(r, 30));
  assert.deepEqual(said, ['waits', 'unsaved', 'refused record.stale'], 'OFFLINE: THE FORM OF A KEPT SAVE REFUSED ONCE SENT IS NOT TOLD');
  h.dispose();
  await forgetOffline();
});

test('OFFLINE: ONLY THE ANSWER OF THE SAVE A FORM STILL KEEPS ACTS ON IT', async () => {
  const { f, said } = form();
  let answer!: (a: Awaited<ReturnType<RecordsApi['command']>>) => void;
  const kept = { ok: false as const, error: { code: 'offline.waiting', params: { key: 'k1' } } };
  keptSave({ whenSent: () => new Promise((ok) => (answer = ok)) }, kept, {}, false, f);
  // a later save kept on its own (the first one had left the phone): that one's answer is the one that counts
  f.kept.current = { key: 'k2', body: '{}' };
  answer({ ok: true, record: { id: 'p1', version: 2, can: {} } });
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual(said, ['waits'], 'OFFLINE: THE ANSWER OF A REPLACED SAVE ACTS ON THE FORM');
});

// rev9 round 2 (#436): a connection the phone calls online but that is dead (wifi without internet).
test('OFFLINE: A SAVE AFTER ONE THAT MAY HAVE REACHED THE SERVER WAITS FOR ITS ANSWER, NEVER SENT AGAINST IT', async () => {
  const net = { up: false };
  const { api, rec, sent } = versioned(net);
  const target = new EventTarget();
  const h = outboxApi(api, 't1', 'p1', { idb: new IDBFactory(), target, networked: () => true });
  await h.ready;
  const { f, said } = form();
  assert.equal(await save(h, f, { status: 'absent', version: 1 }), 'kept');
  // the correction: the first save left the phone, its answer is unknown
  assert.equal(
    await save(h, f, { status: 'present', version: 1 }),
    'refused offline.still_sending',
    'OFFLINE: A SAVE IS KEPT BEHIND ONE THAT MAY HAVE REACHED THE SERVER',
  );
  net.up = true;
  target.dispatchEvent(new Event('online'));
  await new Promise((r) => setTimeout(r, 30));
  assert.deepEqual([sent.length, rec.status], [1, 'absent']);
  assert.deepEqual(said, ['waits', 'unsaved', 'sent v2'], 'OFFLINE: THE ANSWER OF A SAVE THAT LEFT THE PHONE IS LOST TO ITS FORM');
  // the form now holds v2: the correction is saved on it
  assert.equal(await save(h, f, { status: 'present', version: 2 }), 'sent');
  assert.deepEqual([sent.length, rec.status], [2, 'present']);
  h.dispose();
  await forgetOffline();
});

test('OFFLINE: SAVE AGAIN ON A FORM UNCHANGED SINCE ITS KEPT SAVE SAYS AGAIN THAT IT IS KEPT', async () => {
  const net = { up: false };
  const { api } = versioned(net);
  const h = outboxApi(api, 't1', 'p1', { idb: new IDBFactory(), target: new EventTarget(), networked: () => net.up });
  await h.ready;
  const { f, said } = form();
  assert.equal(await save(h, f, { status: 'present', version: 1 }), 'kept');
  said.length = 0;
  assert.equal(await save(h, f, { status: 'present', version: 1 }), 'nothing');
  assert.deepEqual(said, ['waits'], 'OFFLINE: SAVE ON A FORM BACK TO ITS KEPT SAVE SAYS NOTHING');
  h.dispose();
  await forgetOffline();
});

// rev9 round 3 (#443): on a dead connection the phone calls online the browser never says the network is back.
const NEVER = { min: 1e9, max: 1e9 };
test('OFFLINE: BACK WITHOUT AN ONLINE EVENT, ONE PRESS OF SAVE SENDS THE KEPT SAVE', async () => {
  const net = { up: false };
  const { api, rec, sent } = versioned(net);
  const h = outboxApi(api, 't1', 'p1', { idb: new IDBFactory(), target: new EventTarget(), networked: () => true, retry: NEVER });
  await h.ready;
  const { f, said } = form();
  assert.equal(await save(h, f, { status: 'absent', version: 1 }), 'kept');
  await new Promise((r) => setTimeout(r, 30)); // its own send has failed meanwhile
  net.up = true;
  assert.equal(await save(h, f, { status: 'absent', version: 1 }), 'nothing');
  await new Promise((r) => setTimeout(r, 30));
  assert.deepEqual(
    [sent.length, rec.status, said.at(-1)],
    [1, 'absent', 'sent v2 saved'],
    'OFFLINE: SAVE PRESSED AGAIN ON A KEPT SAVE SENDS NOTHING WHEN THE NETWORK IS BACK',
  );
  h.dispose();
  await forgetOffline();
});

test('OFFLINE: BACK WITHOUT AN ONLINE EVENT, A SAVE BEHIND ONE STILL ON ITS WAY SENDS THAT ONE', async () => {
  const net = { up: false };
  const { api, rec, sent } = versioned(net);
  const h = outboxApi(api, 't1', 'p1', { idb: new IDBFactory(), target: new EventTarget(), networked: () => true, retry: NEVER });
  await h.ready;
  const { f, said } = form();
  assert.equal(await save(h, f, { status: 'absent', version: 1 }), 'kept');
  await new Promise((r) => setTimeout(r, 30)); // its own send has failed meanwhile
  net.up = true;
  assert.equal(await save(h, f, { status: 'present', version: 1 }), 'refused offline.still_sending');
  await new Promise((r) => setTimeout(r, 30));
  assert.deepEqual([sent.length, rec.status, said.at(-1)], [1, 'absent', 'sent v2'], 'OFFLINE: A SAVE STILL SENDING IS NEVER SENT WHEN ASKED AGAIN');
  h.dispose();
  await forgetOffline();
});

test('OFFLINE: BACK WITHOUT AN ONLINE EVENT AND NOBODY PRESSING, THE KEPT SAVE IS SENT BY ITSELF', async () => {
  const net = { up: false };
  const { api, rec, sent } = versioned(net);
  let tries = 0;
  const counted = { ...api, command: (...a: Parameters<RecordsApi['command']>) => (tries++, api.command(...a)) } as RecordsApi;
  const h = outboxApi(counted, 't1', 'p1', { idb: new IDBFactory(), target: new EventTarget(), networked: () => true, retry: { min: 10, max: 40 } });
  await h.ready;
  const { f, said } = form();
  assert.equal(await save(h, f, { status: 'absent', version: 1 }), 'kept');
  await new Promise((r) => setTimeout(r, 200));
  // tried again, later each time: at most about one try per 40 ms
  assert.ok(tries > 2, `OFFLINE: A DEAD CONNECTION IS NOT TRIED AGAIN (${tries})`);
  assert.ok(tries < 10, `OFFLINE: A DEAD CONNECTION IS TRIED AGAIN WITHOUT A GROWING DELAY (${tries})`);
  net.up = true;
  // within the top of the delay (40 ms), with room: a delay without a top would be past 100 ms by now
  await new Promise((r) => setTimeout(r, 80));
  assert.deepEqual(
    [sent.length, rec.status, said.at(-1)],
    [1, 'absent', 'sent v2 saved'],
    'OFFLINE: THE NETWORK BACK WITHOUT AN ONLINE EVENT, THE KEPT SAVE IS NEVER SENT',
  );
  h.dispose();
  await forgetOffline();
});

test('OFFLINE: THE PAGE SHOWN AGAIN ASKS FOR A SEND OF THE KEPT WRITES', async () => {
  const net = { up: false };
  const { api, sent } = versioned(net);
  const target = new EventTarget();
  const h = outboxApi(api, 't1', 'p1', { idb: new IDBFactory(), target, networked: () => true, retry: NEVER });
  await h.ready;
  const { f } = form();
  assert.equal(await save(h, f, { status: 'absent', version: 1 }), 'kept');
  await new Promise((r) => setTimeout(r, 30)); // its own send has failed meanwhile
  net.up = true;
  target.dispatchEvent(new Event('focus'));
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(sent.length, 1, 'OFFLINE: THE PAGE SHOWN AGAIN SENDS NOTHING');
  h.dispose();
  await forgetOffline();
});

test('OFFLINE: THE TOAST OF A SEND GOES WITH THE NEXT PAGE ONLY WHILE IT SHOWS', () => {
  assert.equal(sentToastKept(1000, 1000 + 2000), true, 'OFFLINE: THE TOAST OF A SEND IS LOST WITH THE PAGE ITS FORM WENT TO');
  assert.equal(sentToastKept(1000, 1000 + SENT_TOAST_KEPT_MS + 1), false, 'OFFLINE: THE TOAST OF A SEND SHOWS AGAIN ON A PAGE OPENED MUCH LATER');
  assert.equal(sentToastKept(0, 5000), false);
});
