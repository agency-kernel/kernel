// Popups (ADR 036): which one is on screen, and what the person did with it. The server picks them; this asks at three
// moments (the app opens, a page opens, a command succeeded), one dialog at a time, and never on a timer. No React and
// no DOM here: a renderer draws the state and calls back.
import { interpolate } from './core.ts';
import type { ReasonCode } from '@s4/schema';

export type PopupAction = { route?: string; acknowledge?: boolean; close?: boolean; label?: string };
/** A popup as drawn: its texts in the reader's language, their values filled in. */
export type Popup = {
  id: string;
  revision: number;
  as: 'dialog' | 'sheet' | 'banner' | 'screen';
  blocking: boolean;
  title: string;
  text: string | null;
  actions: PopupAction[];
  /** The person may still put it off. */
  snooze: boolean;
};
export type PopupAnswer = { popup: Popup | null; banners: Popup[] };
export type PopupMark = 'shown' | 'close' | 'snooze' | 'done';
export type MarkAnswer = { ok: true } | { ok: false; error: ReasonCode };

const SHAPES = ['dialog', 'sheet', 'banner', 'screen'] as const;

function popupOf(j: any, locale: string): Popup | null {
  if (!j || typeof j.id !== 'string') return null;
  const params = Object.fromEntries(
    Object.entries(j.params ?? {}).map(([k, v]) => [k, typeof v === 'number' ? new Intl.NumberFormat(locale).format(v) : String(v ?? '')]),
  );
  return {
    id: j.id,
    revision: Number(j.revision),
    // a shape this build does not know is drawn as a dialog
    as: SHAPES.includes(j.as) ? j.as : 'dialog',
    blocking: j.blocking === true,
    title: interpolate(String(j.title ?? ''), params),
    text: typeof j.text === 'string' ? interpolate(j.text, params) : null,
    actions: Array.isArray(j.actions) ? j.actions : [],
    snooze: j.snooze === true,
  };
}

/** The answer of `GET /v1/popups/now`. */
export function popupAnswerOf(j: any, locale: string): PopupAnswer {
  return { popup: popupOf(j?.popup, locale), banners: (Array.isArray(j?.banners) ? j.banners : []).flatMap((b: any) => popupOf(b, locale) ?? []) };
}

export type PopupState = { popup: Popup | null; banners: Popup[]; error: { id: string; reason: ReasonCode } | null };
export type PopupDeps = {
  /** The server's answer at a moment; a rejection counts as none. */
  ask(at: string, seen: string[]): Promise<PopupAnswer>;
  mark(id: string, revision: number, mark: PopupMark): Promise<MarkAnswer>;
  /** Resolves once no form has unsaved input and no other dialog is open. */
  free(): Promise<void>;
  go(route: string): void;
  changed(s: PopupState): void;
};
export type PopupFlow = ReturnType<typeof createPopupFlow>;

/** Most popups shown in a row: a server that keeps answering one never holds the person in a loop. */
const IN_A_ROW = 10;
const leadsTo = (p: Popup, route: string) => p.actions.some((a) => a.route === route);

export function createPopupFlow(d: PopupDeps) {
  // moments still to ask about; the first is the one being asked
  let queue: string[] = [];
  let route = '';
  let asking = false;
  let stopped = false;
  let asked = 0;
  let acting = false;
  // closed since the queue was last empty: an `every_time` popup would come straight back
  const seen = new Set<string>();
  const marked = new Set<string>();
  let shown: { p: Popup; at: string } | null = null;
  let banners: { at: string; list: Popup[] }[] = [];
  let error: PopupState['error'] = null;

  const all = () => {
    const ids = new Set<string>();
    return banners.flatMap((b) => b.list).filter((b) => !seen.has(b.id) && !ids.has(b.id) && ids.add(b.id));
  };
  const emit = () => !stopped && d.changed({ popup: shown?.p ?? null, banners: all(), error });
  const markOnce = (p: Popup) => {
    const k = `${p.id}:${p.revision}`;
    if (marked.has(k)) return;
    marked.add(k);
    void d.mark(p.id, p.revision, 'shown').catch(() => {});
  };
  const send = (p: Popup, m: PopupMark): Promise<MarkAnswer> =>
    d.mark(p.id, p.revision, m).catch(() => ({ ok: false as const, error: { code: 'network.unreachable', params: {} } }));

  async function drain() {
    if (asking) return;
    asking = true;
    while (!stopped && !shown && queue.length) {
      const at = queue[0];
      const current = () => !stopped && queue[0] === at;
      await d.free();
      if (!current()) continue;
      const a = asked++ < IN_A_ROW ? await d.ask(at, [...seen]).catch(() => null) : null;
      if (!current()) continue;
      banners = [...banners.filter((b) => b.at !== at), { at, list: a?.banners ?? [] }];
      all().forEach(markOnce);
      const p = a?.popup;
      // a blocking popup never covers the page its own button leads to
      if (!p || seen.has(p.id) || (p.blocking && leadsTo(p, route))) {
        queue.shift();
        emit();
        continue;
      }
      emit();
      await d.free();
      if (!current()) continue;
      shown = { p, at };
      markOnce(p);
      emit();
    }
    asking = false;
  }
  /** A new moment after the last ones were settled: what was closed then may come again. */
  const fresh = () => {
    if (shown || asking || queue.length) return;
    seen.clear();
    asked = 0;
  };
  const hide = () => {
    shown = null;
    error = null;
  };

  /** Runs `mark` for a button; true when the popup may go. A refusal keeps it on screen with its reason. */
  async function settle(p: Popup, m: PopupMark): Promise<boolean> {
    const r = await send(p, m);
    // no longer meant for this person, or its text changed: the next answer decides
    if (r.ok || r.error.code === 'record.not_found' || r.error.code === 'record.stale') return true;
    error = { id: p.id, reason: r.error };
    return false;
  }

  async function act(p: Popup, what: PopupAction | 'snooze') {
    const dialog = shown?.p === p;
    if (acting || (!dialog && !all().includes(p))) return;
    const at = shown?.at;
    const gone = () => {
      if (shown?.p === p) hide();
      else error = null;
      banners = banners.map((b) => ({ ...b, list: b.list.filter((x) => x.id !== p.id) }));
      // a blocking one is never `seen`: only the server ends it
      if (!p.blocking) seen.add(p.id);
      emit();
    };
    if (what !== 'snooze' && what.close) {
      if (p.blocking) return;
      gone();
      await send(p, 'close');
    } else if (what !== 'snooze' && what.route) {
      // the button answers this moment: the next page is its own
      const leaving = what.route !== route;
      if (dialog) queue = queue.filter((q) => q !== at && !(leaving && q.startsWith('page:')));
      gone();
      if (!p.blocking) void send(p, 'close');
      d.go(what.route);
      if (leaving) return;
    } else {
      acting = true;
      const ok = await settle(p, what === 'snooze' ? 'snooze' : 'done');
      acting = false;
      if (!ok) return emit();
      gone();
    }
    void drain();
  }

  return {
    /** The app opened on `r`. */
    start(r: string) {
      route = r;
      queue = ['sign_in', `page:${r}`];
      void drain();
    },
    /** Another page opened. What belonged to the page left goes, except a blocking popup its page did not settle. */
    page(r: string) {
      if (r === route) return;
      fresh();
      const old = shown;
      route = r;
      queue = [...queue.filter((q) => !q.startsWith('page:')), `page:${r}`];
      banners = banners.filter((b) => b.at === 'sign_in');
      if (old && (old.p.blocking ? leadsTo(old.p, r) : old.at.startsWith('page:'))) {
        queue = queue.filter((q) => q !== old.at || q === `page:${r}`);
        hide();
        seen.clear();
      }
      emit();
      void drain();
    },
    /** A command (`<entity>.<command>`) succeeded. */
    after(command: string) {
      fresh();
      const at = `after:${command}`;
      // before the page it may lead to: the popup is about what was just done
      const i = queue.findIndex((q) => q.startsWith('page:'));
      const live = asking || shown ? Math.max(i, 1) : i;
      if (!queue.includes(at)) queue.splice(live < 0 ? queue.length : live, 0, at);
      void drain();
    },
    act,
    stop() {
      stopped = true;
    },
  };
}

// What makes a popup wait: a form with unsaved input, a native sheet. Counted, since several may be open.
let holds = 0;
let waiting: (() => void)[] = [];
/** Popups wait until the returned function is called. */
export function holdPopups(): () => void {
  let on = true;
  holds++;
  return () => {
    if (!on) return;
    on = false;
    if (--holds > 0) return;
    const now = waiting;
    waiting = [];
    now.forEach((f) => f());
  };
}
/** Whether a form has unsaved input now (or a native sheet is open): what a page that loads again would lose. */
export const inputHeld = (): boolean => holds > 0;
export const popupsFree = (): Promise<void> => (holds === 0 ? Promise.resolve() : new Promise<void>((r) => waiting.push(r)).then(popupsFree));
