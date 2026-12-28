// k-offline-queue part 3: the signed-in account's outbox between the records api and every block that writes. A write
// of a form the agency lets wait (`offline.forms`) then waits on the phone when it meets no network or an answer that
// decides nothing, and the waiting writes are sent at start and each time the network comes back. Until the agency's
// settings are read every write is sent as before, so nothing waits on a guess.
import { createOutbox, indexedDbStore, outboxName, releaseOutbox, setActiveOutbox, type Flushed, type Outbox } from './offline.ts';
import { replayKey, type RecordsApi } from './records.ts';

/** A write's answer that says it is kept on this phone, to be sent when the network is back (`outboxApi`). */
export const keptOffline = (r: { ok: boolean; error?: { code: string } }): boolean => !r.ok && r.error?.code === 'offline.waiting';

/** The key of a kept write (`keptOffline`), for a later save of the same form to replace it and to wait for its answer. */
export const keptKey = (r: { ok: boolean; error?: { code: string; params?: Record<string, string> } }): string | null =>
  keptOffline(r) ? r.error?.params?.key || null : null;

type Answer = Awaited<ReturnType<RecordsApi['command']>>;
/** Two sends told before the page could show them are told together, none lost. */
export const mergeFlushed = (a: Flushed | null, b: Flushed): Flushed =>
  a ? { sent: a.sent + b.sent, refused: [...a.refused, ...b.refused], answered: [...a.answered, ...b.answered], left: b.left } : b;

/** What the shell says of a send: how many were sent, and each write dropped with what it was (`what`: the command's
 *  label, or its entity's) and why. */
export async function flushedText(
  f: Flushed,
  s: (key: string) => string,
  labelOf: (command: string) => Promise<string>,
  interpolate: (t: string, p: Record<string, string>) => string,
): Promise<string> {
  const told: string[] = [];
  if (f.sent > 0) told.push(interpolate(s('toast.offline_sent'), { count: String(f.sent) }));
  for (const r of f.refused)
    told.push(
      interpolate(s('toast.offline_refused'), { what: await labelOf(r.write.command), reason: interpolate(s(`reason.${r.error.code}`), r.error.params) }),
    );
  return told.join(' ');
}

/** How long after it is shown the toast of a send of kept writes still goes with the next page (its form went to its
 *  next page): about while it shows, never to a page opened much later. */
export const SENT_TOAST_KEPT_MS = 10_000;
/** The toast of a send shown at `shownAt` (0: none) goes with a page loaded `now`. */
export const sentToastKept = (shownAt: number, now: number): boolean => shownAt > 0 && now - shownAt <= SENT_TOAST_KEPT_MS;

/** What a form does with its save kept on this phone (web and native alike). */
export type KeptForm = {
  /** The form's kept save: its key and the body it sent. */
  kept: { current: { key: string; body: string } | null };
  /** The form is gone (another record, another page): an answer acts on nothing. */
  gone: () => boolean;
  /** What a save of the form would send now. */
  body: () => unknown;
  /** Asks for a send of the writes kept on this phone (the network may be back without the browser saying so). */
  retry: () => void;
  /** Says the save waits on this phone and the form can be left (true), or neither (false). */
  waiting: (on: boolean) => void;
  /** The write was refused once sent: the form shows why and is not saved. */
  refused: (a: Answer) => void;
  /** The write was sent. Nothing edited since the kept save (`unchanged`): the form is saved, and goes on as a save
   *  online does; else it takes the record's new version, and what was edited since is still to save. */
  sent: (a: Answer, unchanged: boolean) => void;
};

/** The options of a form's save: a later save replaces the one still kept (`replaces`); none when nothing is kept. */
export const keptOptions = (f: Pick<KeptForm, 'kept'>): { replaces?: string } => (f.kept.current ? { replaces: f.kept.current.key } : {});

/** The save already kept on this phone, unchanged since: there is nothing to send again (a second press offline would
 *  otherwise keep a second write, two records once sent). The form says again that it is kept (an edit undone by hand). */
export const sameAsKept = (f: Pick<KeptForm, 'kept' | 'waiting' | 'retry'>, body: unknown): boolean => {
  if (f.kept.current?.body !== JSON.stringify(body)) return false;
  f.waiting(true);
  f.retry();
  return true;
};

/** The form's earlier save may have reached the server and is not answered yet: this one was not sent. */
const stillSending = (r: unknown): boolean => (r as { error?: { code?: string } } | null)?.error?.code === 'offline.still_sending';

/** After a save: when it is kept, remembers it and waits for its answer, and returns true; else forgets any kept save
 *  (the write was answered) and returns false. An edit made while the save was on its way is not kept: the form then
 *  says neither that it waits nor that it can be left. */
export function keptSave(api: Pick<RecordsApi, 'whenSent'>, r: Parameters<typeof keptKey>[0], body: unknown, editedSince: boolean, f: KeptForm): boolean {
  const key = keptKey(r);
  if (!key) {
    // the earlier save is still the form's: its answer is the one awaited
    if (!stillSending(r)) f.kept.current = null;
    return false;
  }
  f.kept.current = { key, body: JSON.stringify(body) };
  f.waiting(!editedSince);
  void api.whenSent(key)?.then((a) => {
    // gone, or replaced by a later kept save of the form: that one's answer is the one that counts
    if (f.gone() || f.kept.current?.key !== key) return;
    const unchanged = f.kept.current.body === JSON.stringify(f.body());
    f.kept.current = null;
    f.waiting(false);
    if (a.ok) f.sent(a, unchanged);
    else f.refused(a);
  });
  return true;
}

export type OutboxHost = {
  /** The records api whose writes go through the outbox (a dry run, or a write that brings its own key, does not). */
  api: RecordsApi;
  /** The outbox once the settings are read; null when the agency's settings or the phone's store are missing. */
  ready: Promise<Outbox | null>;
  /** Sends the waiting writes now. */
  flush: () => Promise<void>;
  /** Stops listening and lets the account's outbox go (another account, or the page is gone). */
  dispose: () => void;
};

/** `idb`: the phone's store (none: nothing waits). `target`: what says the network came back (`online`). `onFlushed`:
 *  what a send of waiting writes did, when it sent or dropped any (a dropped one is explained there). */
export function outboxApi(
  api: RecordsApi,
  tenant: string,
  person: string,
  o: {
    idb?: IDBFactory;
    target?: Pick<EventTarget, 'addEventListener' | 'removeEventListener'>;
    networked?: () => boolean;
    onFlushed?: (f: Flushed) => void;
    /** The delays of the sends tried again while writes wait and the phone says it is online: from `min`, doubled
     *  after each, at most `max` (ms). */
    retry?: { min: number; max: number };
  } = {},
): OutboxHost {
  let box: Outbox | null = null;
  let gone = false;
  let signedOut = false;
  const store = o.idb && person ? indexedDbStore(outboxName(tenant, person), o.idb) : null;
  // the account's writes are emptied at sign-out whether its settings were read or not: some may wait from before
  const held = { clear: () => ((signedOut = true), box ? box.clear() : store ? store.clear() : Promise.resolve()) };
  if (store) {
    setActiveOutbox(held);
    // opened at once, not at the first write: a sign-out in another page then closes it here (the store says it is
    // gone), instead of a page that never opened it making it again and keeping a write after the sign-out
    void store.all().catch(() => undefined);
  }
  // the forms waiting for the answer of a write they kept, by its key
  const waiters = new Map<string, ((a: Awaited<ReturnType<RecordsApi['command']>>) => void)[]>();
  const answer = (key: string, a: Awaited<ReturnType<RecordsApi['command']>>) => {
    for (const f of waiters.get(key) ?? []) f(a);
    waiters.delete(key);
  };
  const told = (f: Flushed) => {
    if (gone) return;
    for (const { write, answer: a } of f.answered) answer(write.key, a as Awaited<ReturnType<RecordsApi['command']>>);
    for (const { write, error } of f.refused) answer(write.key, { ok: false, error });
    o.onFlushed?.(f);
  };
  // A connection the phone calls online but that is dead (wifi without internet) never says it came back: while
  // writes wait and the phone says it is online, the send is tried again by itself, later each time, up to a top.
  const networked = o.networked ?? (() => true);
  const tries = o.retry ?? { min: 2000, max: 60000 };
  let delay = tries.min;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const again = (left: number) => {
    clearTimeout(timer);
    timer = undefined;
    if (!left) delay = tries.min;
    if (gone || !left || !networked()) return;
    timer = setTimeout(() => void flush(), delay);
    delay = Math.min(delay * 2, tries.max);
  };
  const flush = async () => {
    if (!box || gone) return;
    const f = await box.flush().catch(() => null);
    again(f ? f.left : 1);
  };
  // the settings, read at start and again when the network is back while none were read (the app opened offline)
  let reading: Promise<Outbox | null> | null = null;
  const start = (): Promise<Outbox | null> =>
    (reading ??= (store ? api.offline() : Promise.resolve(null)).then(
      (s) => {
        reading = null;
        if (gone || signedOut || !s || !store || box) return box;
        // every send is told by the outbox itself, one a write started included; a page that is gone tells nothing
        // a page that is gone is never online: a send it asked for before (a try again) sends nothing
        box = createOutbox(api.command, store, s, { newKey: replayKey, networked: () => !gone && networked(), onFlushed: told });
        void flush();
        return box;
      },
      () => ((reading = null), null),
    ));
  const ready = start();
  const online = () => void (box ? flush() : start());
  // the network back, or the page shown again (it may have been away a long while): a send is asked for now
  const shown = () => ((delay = tries.min), online());
  o.target?.addEventListener('online', shown);
  o.target?.addEventListener('focus', shown);
  o.target?.addEventListener('pageshow', shown);
  return {
    api: {
      ...api,
      command: async (id, args, body, opts = {}) => {
        if (!box || opts.dryRun || opts.key) return api.command(id, args, body, opts);
        const r = await box.write(id, args, body, { replaces: opts.replaces });
        // kept, or behind one still on its way: a send is asked for now (and tried again while writes wait)
        if (r.waiting || (!r.ok && r.error?.code === 'offline.still_sending')) void flush();
        // kept: every block that shows a write's reason says it waits on this phone; the key names it for a later save
        // of the same form (`replaces`) and for its answer (`whenSent`)
        return (r.waiting ? { ok: false, error: { code: 'offline.waiting', params: { key: r.key ?? '' } } } : r) as Awaited<ReturnType<RecordsApi['command']>>;
      },
      whenSent: (key) => new Promise((ok) => waiters.set(key, [...(waiters.get(key) ?? []), ok])),
      sendKept: () => void flush(),
    },
    ready,
    flush,
    dispose() {
      gone = true;
      clearTimeout(timer);
      o.target?.removeEventListener('online', shown);
      o.target?.removeEventListener('focus', shown);
      o.target?.removeEventListener('pageshow', shown);
      releaseOutbox(held);
    },
  };
}
