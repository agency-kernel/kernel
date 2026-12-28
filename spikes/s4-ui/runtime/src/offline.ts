// k-offline-queue part 2: the writes a phone keeps while it has no network, and sends later, in order, once each.
//
// A write of a form the agency lets wait (`offline.forms`) that meets no network, or a server that could not answer
// (5xx), or an answer that says nothing of the write itself (429 too many writes, 401 a session that ended, 408),
// waits in the store of that account (tenant and person): never another account's, and emptied at sign-out.
// Each keeps the replay key it was first sent with, so a resend after an answer that was lost is written once
// (`Idempotency-Key`, kernel replay). Sent again in order: written, done; refused (4xx), dropped and explained, and the
// rest go on; no network again, kept, and the rest wait behind it (the order the person wrote them in).
import type { ReasonCode } from '@s4/schema';

/** What the agency lets this person's phone keep (`GET /v1/me/offline`). */
export type OfflineSettings = {
  forms: string[];
  keep_days: number;
  queue_max: number;
  replay_window_minutes: number;
};

/** The answer of `GET /v1/me/offline`, or null for one that is not that (nothing then waits). */
export function offlineSettingsOf(j: unknown): OfflineSettings | null {
  const o = j as Partial<OfflineSettings> | null;
  if (!o || !Array.isArray(o.forms) || ![o.keep_days, o.queue_max, o.replay_window_minutes].every((n) => typeof n === 'number')) return null;
  return {
    forms: o.forms.map(String),
    keep_days: o.keep_days!,
    queue_max: o.queue_max!,
    replay_window_minutes: o.replay_window_minutes!,
  };
}

/** One waiting write: the command with its inputs, its replay key, its place in the account's order (`seq`, never
 *  the clock), when it was written, and the first moment it was sent to a server that may have kept it (a lost
 *  answer, a 5xx): never moved later, as the kernel counts the key's window from the first send. */
export type Waiting = {
  key: string;
  command: string;
  args: Record<string, string>;
  body?: Record<string, unknown>;
  seq: number;
  at: number;
  reached?: number;
};

/** Where the waiting writes of one account live. */
export interface OutboxStore {
  all(): Promise<Waiting[]>;
  put(w: Waiting): Promise<void>;
  remove(key: string): Promise<void>;
  clear(): Promise<void>;
  /** True once the store was emptied (this page's sign-out, or another page's): it keeps nothing after. */
  gone?(): boolean;
}

/** A store in the page only (tests; and where IndexedDB is refused, a private window: the writes then wait until the
 *  page closes). */
export function memoryStore(): OutboxStore {
  const m = new Map<string, Waiting>();
  return {
    all: async () => [...m.values()],
    put: async (w) => void m.set(w.key, structuredClone(w)),
    remove: async (k) => void m.delete(k),
    clear: async () => m.clear(),
  };
}

/** The IndexedDB name of an account's store: the tenant and the person, never anything they wrote. */
export const outboxName = (tenant: string, person: string) => `s4.outbox.${tenant}.${person}`;

/** An account's store in IndexedDB (web and the native web build); one database each, so clearing one account
 *  never reads another's. */
export function indexedDbStore(name: string, idb: IDBFactory = globalThis.indexedDB): OutboxStore {
  let db: Promise<IDBDatabase> | null = null;
  // emptied (sign-out): a later write never opens, so never recreates, the signed-out account's database
  let gone = false;
  const open = () =>
    (db ??= new Promise((ok, no) => {
      const r = idb.open(name, 1);
      r.onupgradeneeded = () => void r.result.createObjectStore('writes', { keyPath: 'key' });
      r.onsuccess = () => {
        // another page signs this account out (it deletes the store): let go at once, so the delete is never blocked
        r.result.onversionchange = () => {
          r.result.close();
          db = null;
          gone = true;
        };
        ok(r.result);
      };
      r.onerror = () => no(r.error);
    }));
  const run = <T>(mode: IDBTransactionMode, f: (s: IDBObjectStore) => IDBRequest<T>) =>
    open().then(
      (d) =>
        new Promise<T>((ok, no) => {
          const r = f(d.transaction('writes', mode).objectStore('writes'));
          r.onsuccess = () => ok(r.result);
          r.onerror = () => no(r.error);
        }),
    );
  return {
    all: () => (gone ? Promise.resolve([]) : run('readonly', (s) => s.getAll() as IDBRequest<Waiting[]>)),
    put: (w) => (gone ? Promise.resolve() : run('readwrite', (s) => s.put(w)).then(() => undefined)),
    remove: (k) => (gone ? Promise.resolve() : run('readwrite', (s) => s.delete(k)).then(() => undefined)),
    gone: () => gone,
    clear: async () => {
      gone = true;
      (await db?.catch(() => null))?.close();
      db = null;
      await new Promise<void>((ok) => {
        const r = idb.deleteDatabase(name);
        r.onsuccess = r.onerror = r.onblocked = () => ok();
      });
    },
  };
}

/** The writer the outbox sends through (`RecordsApi.command`). */
export type Sender = (
  command: string,
  args: Record<string, string>,
  body: Record<string, unknown> | undefined,
  opts: { key: string },
) => Promise<{ ok: boolean; error?: ReasonCode; status?: number; record?: unknown }>;

/** A write's outcome: written (or refused) now, or waiting to be sent. */
/** A kept write answers `waiting` with its key: a later save of the same form replaces it (`replaces`) while it has
 *  not left the phone. */
export type Sent = Awaited<ReturnType<Sender>> & { waiting?: true; key?: string };

/** What a send of the waiting writes did; `refused` holds each dropped write with the reason shown for it. */
/** What a send of the waiting writes did; `refused` holds each dropped write with the reason shown for it, `answered`
 *  each written one with the server's answer (a form that kept it takes the record's new version). */
export type Flushed = {
  sent: number;
  refused: { write: Waiting; error: ReasonCode }[];
  answered: { write: Waiting; answer: Awaited<ReturnType<Sender>> }[];
  left: number;
};

const DAY = 86_400_000;
const ok = () => true;
const no = () => false;
const remaining = (d: Flushed) => d.left;
const MINUTE = 60_000;
/** Answers that decide nothing about the write: too many writes (429), the session ended (401), the request timed
 *  out (408), the server could not answer (5xx). The write waits, as without network; any other answer is final. */
export const undecided = (status?: number) => status === 401 || status === 408 || status === 429 || (status !== undefined && status >= 500);
/** Of those, the ones where the server may have written it before failing (a 5xx): its key's window then runs. */
const mayHaveWritten = (status?: number) => status !== undefined && status >= 500;

/** `networked`: false when the device knows it has no network (`navigator.onLine`): nothing is sent then, so a write
 *  that never left is never taken for one the server may have kept. Every write and every send of the waiting ones
 *  runs one after another, so a write never overtakes an earlier one. */
export function createOutbox(
  send: Sender,
  store: OutboxStore,
  settings: OfflineSettings | null,
  o: { now?: () => number; newKey: () => string; networked?: () => boolean; onFlushed?: (f: Flushed) => void },
) {
  const now = o.now ?? Date.now;
  const networked = o.networked ?? (() => true);
  const waits = (command: string) => !!settings && settings.queue_max > 0 && settings.keep_days > 0 && settings.forms.includes(command.split('.')[0]);
  // emptied at sign-out, here or by another page of the account: nothing is kept or removed after, whatever was in flight
  let closed = false;
  const shut = () => closed || !!store.gone?.();
  let chain: Promise<unknown> = Promise.resolve();
  const serial = <T>(f: () => Promise<T>): Promise<T> => {
    const r = chain.then(f, f);
    chain = r.catch(() => undefined);
    return r;
  };
  const put = (w: Waiting) => (closed ? Promise.resolve() : store.put(w));
  const remove = (k: string) => (closed ? Promise.resolve() : store.remove(k));
  const sorted = async () => (await store.all()).sort((a, b) => a.seq - b.seq);
  // a send asked while one runs is one more pass after it; asked while one waits to start, that same one
  let queued: Promise<Flushed> | null = null;

  async function pass(): Promise<Flushed> {
    const all = shut() ? [] : await sorted();
    const done: Flushed = { sent: 0, refused: [], answered: [], left: all.length };
    // no settings read (a phone that started offline): nothing is sent, and nothing dropped as expired
    if (!settings || !networked()) return done;
    for (const w of all) {
      if (shut()) break;
      const drop = async (error: ReasonCode) => {
        await remove(w.key);
        done.refused.push({ write: w, error });
        done.left--;
      };
      // the server may have written it (a send left the phone), and no longer remembers its key, or the write is past
      // the days it may wait: sending it again could make it twice, and asking to enter it again too
      const old = now() - w.at > settings.keep_days * DAY;
      if (w.reached !== undefined && (old || now() - w.reached > settings.replay_window_minutes * MINUTE)) {
        await drop({ code: 'offline.unsure', params: {} });
        continue;
      }
      if (old) {
        await drop({ code: 'offline.expired', params: { days: String(settings.keep_days) } });
        continue;
      }
      const r = await attempt(w);
      if (!r || undecided(r.status)) break;
      if (r.ok) {
        await remove(w.key);
        done.sent++;
        done.answered.push({ write: w, answer: r });
        done.left--;
      } else await drop(r.error ?? { code: 'internal.error', params: {} });
    }
    // every send is told, also one a write started behind waiting ones: a dropped write is explained to someone
    if (done.sent > 0 || done.refused.length > 0) o.onFlushed?.(done);
    return done;
  }

  /** Sends a stored write. Before it leaves, the moment it may reach the server is stored with it (kept from an
   *  earlier send), so a page closed during the send, or an answer lost, never sends it again past its key's window.
   *  An answer that says it was not written (401, 408, 429) takes that moment back; a thrown send or a 5xx keeps it.
   *  Kept: null or the undecided answer. Done or refused: the answer, the write removed only when written. */
  async function attempt(w: Waiting): Promise<Awaited<ReturnType<Sender>> | null> {
    await leave(w);
    return go(w);
  }
  /** Stores the moment a write may reach the server, before it leaves. */
  const leave = (w: Waiting) => put({ ...w, reached: w.reached ?? now() });
  /** Sends a write whose moment is stored (`leave`); takes that moment back when the answer says nothing was written. */
  async function go(w: Waiting): Promise<Awaited<ReturnType<Sender>> | null> {
    let r: Awaited<ReturnType<Sender>> | null = null;
    try {
      r = await send(w.command, w.args, w.body, { key: w.key });
    } catch {
      return null;
    }
    if (undecided(r.status) && !mayHaveWritten(r.status)) await put(w);
    return r;
  }

  const outbox = {
    /** Sends a write; one of an offline form that meets no network, or an answer that decides nothing, waits instead.
     *  A write of any other form, with no settings read, or after sign-out, is sent as before: a lost network throws. */
    write(command: string, args: Record<string, string>, body?: Record<string, unknown>, opts: { replaces?: string } = {}): Promise<Sent> {
      const key = o.newKey();
      if (!waits(command) || shut()) return send(command, args, body, { key });
      return serial(async (): Promise<Sent> => {
        if (shut()) return send(command, args, body, { key });
        // a store the phone refuses (a full disk, a database the browser closed) keeps nothing: the write goes as
        // without the outbox, so a person with a good network can still save
        const direct = () => send(command, args, body, { key });
        const waiting = await store.all().catch(() => null);
        if (!waiting) return direct();
        // not kept, and earlier writes wait: they go first (we are in the serial line already, so the pass runs here),
        // and this one only once none is left; else it is lost as a lost network is, never sent ahead of them
        const unkept = async (): Promise<Sent> => {
          const left = waiting.length ? await pass().then(remaining, () => 1) : 0;
          if (left > 0) throw new TypeError('Failed to fetch');
          return direct();
        };
        // a later save of the same form, its earlier one still kept and never sent: that one is replaced, in its
        // place in the order and with its key, so a correction made offline is what is sent, once. One that may have
        // reached the server (it left the phone) is not changed: the new save waits behind it.
        const earlier = opts.replaces ? waiting.find((x) => x.key === opts.replaces) : undefined;
        // one that left the phone may have reached the server, on a connection the phone calls online but that is dead
        // (wifi without internet): the save after it cannot be sent before its answer is known (it would be checked
        // against the old version, or make a second record), nor replace it. The form says so and stays unsaved.
        if (earlier && earlier.reached !== undefined) return { ok: false, error: { code: 'offline.still_sending', params: {} } };
        if (earlier) {
          if (shut()) return direct();
          if (!(await put({ ...earlier, command, args, body, at: now() }).then(ok, no))) return unkept();
          if (networked()) void outbox.flush().catch(() => undefined);
          return { ok: false, waiting: true, key: earlier.key };
        }
        const w: Waiting = { key, command, args, body, seq: Math.max(0, ...waiting.map((x) => x.seq)) + 1, at: now() };
        const kept = async (): Promise<Sent> => {
          if (waiting.length >= settings!.queue_max) return { ok: false, error: { code: 'offline.queue_full', params: { max: String(settings!.queue_max) } } };
          if (shut()) return direct();
          if (!(await put(w).then(ok, no))) return unkept();
          return { ok: false, waiting: true, key };
        };
        if (!networked()) return kept();
        // a write is never sent before one the person wrote earlier: it waits behind them, and they go next
        if (waiting.length) {
          const r = await kept();
          void outbox.flush().catch(() => undefined);
          return r;
        }
        // kept before it leaves: a page closed during the send keeps the write, and knows it may be on the server
        if (!(await leave(w).then(ok, no))) return direct();
        const r = await go(w).catch(() => null);
        if (r && !undecided(r.status)) {
          // the answer stands even when the phone cannot forget the write: its key keeps a resend single
          await remove(w.key).catch(() => undefined);
          return r;
        }
        // emptied meanwhile (a sign-out): nothing was kept, so the write answers as if sent without the outbox
        if (shut()) {
          if (!r) throw new TypeError('Failed to fetch');
          return r;
        }
        return { ok: false, waiting: true, key };
      });
    },
    /** How many writes wait. */
    waiting: async () => (await store.all()).length,
    /** Sends the waiting writes, in the order they were written, after any write or send already running. */
    flush(): Promise<Flushed> {
      return (queued ??= serial(() => {
        queued = null;
        return pass();
      }));
    },
    /** Forgets every waiting write of this account (sign-out), at once: a send in flight keeps nothing after. */
    clear(): Promise<void> {
      closed = true;
      return store.clear();
    },
  };
  return outbox;
}
export type Outbox = ReturnType<typeof createOutbox>;

// The signed-in account's waiting writes, so a sign-out empties them (`forgetOffline`, called by `signOut`): an outbox,
// or the host's hold on the account's store, named as soon as the person is known, settings read or not.
type Held = Pick<Outbox, 'clear'>;
let active: Held | null = null;
/** Names what holds the signed-in account's waiting writes (null at sign-out). */
export function setActiveOutbox(o: Held | null): void {
  active = o;
}
/** Lets it go when its page or account is gone, unless another took its place since. */
export function releaseOutbox(o: Held): void {
  if (active === o) active = null;
}
/** Empties and forgets the signed-in account's outbox: nothing that person wrote stays on the phone. */
export function forgetOffline(): Promise<void> {
  const o = active;
  active = null;
  return o ? o.clear().catch(() => undefined) : Promise.resolve();
}
