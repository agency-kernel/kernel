// The inbox read that keeps itself up to date, shared by the bell, the navigation counts and the inbox block
// (k-inbox-live), platform-neutral. A new message shows without a reload: the inbox is read again after the seconds the
// server names (the agency's `messaging.inbox_refresh_seconds`), when the page comes back to the front, and when any
// part of this page marks a message. Nothing is read while the page is hidden.
import { useEffect, useState } from 'react';
import type { Inbox } from '@s4/runtime';
import type { ReasonCode } from '@s4/schema';

export type InboxApi = { inbox(id: string, o: { unread?: boolean }): Promise<Inbox | { error: ReasonCode }> };
export type InboxRead = Inbox | { error: ReasonCode };

/** Seconds to the next read when the server named none (a failed read, an older server). */
export const REFRESH_DEFAULT = 60;
/** The next read, in ms: what the server named, never under a second (no busy loop on a bad value). */
export const refreshMs = (r: InboxRead | null): number => {
  const s = r && !('error' in r) ? r.refresh_seconds : undefined;
  return Math.max(typeof s === 'number' && Number.isFinite(s) ? s : REFRESH_DEFAULT, 1) * 1000;
};

const listeners = new Set<() => void>();
/** Tells every inbox reader on this page that a message was marked. */
export const inboxChanged = (): void => listeners.forEach((f) => f());

type Page = { hidden: boolean; addEventListener(t: 'visibilitychange', f: () => void): void; removeEventListener(t: 'visibilitychange', f: () => void): void };
const pageOf = (): Page | undefined => (globalThis as { document?: Page }).document;

/** Reads now, then keeps reading; `got` receives every answer. A read that fails to reach the server keeps what was
 *  shown and is tried again at the next turn. Returns how to stop. */
export function followInbox(read: () => Promise<InboxRead>, got: (r: InboxRead) => void, page: Page | undefined = pageOf()): () => void {
  let on = true;
  let turn = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const next = async () => {
    clearTimeout(timer);
    const mine = ++turn;
    const r = await read().catch(() => null);
    // a later read started meanwhile: its answer is the newer one
    if (!on || mine !== turn) return;
    if (r) got(r);
    if (!page?.hidden) timer = setTimeout(next, refreshMs(r));
  };
  const shown = () => {
    if (page?.hidden) clearTimeout(timer);
    else void next();
  };
  void next();
  listeners.add(next);
  page?.addEventListener('visibilitychange', shown);
  return () => {
    on = false;
    clearTimeout(timer);
    listeners.delete(next);
    page?.removeEventListener('visibilitychange', shown);
  };
}

/** The latest answer of an inbox query, kept up to date; null before the first, and always without a `query`. */
export function useInbox(api: Partial<InboxApi>, query: string | undefined, unread: boolean, tick: unknown): InboxRead | null {
  const [read, setRead] = useState<InboxRead | null>(null);
  useEffect(() => {
    if (query === undefined || !api.inbox) return setRead(null);
    return followInbox(() => api.inbox!(query, { unread }), setRead);
  }, [query, unread, tick]);
  return read;
}
