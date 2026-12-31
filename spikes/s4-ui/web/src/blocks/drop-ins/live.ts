// The drop-ins read that keeps itself up to date (f-permanences), platform-neutral, on the inbox's pattern
// (`followInbox`): read now, again every minute while the page is in front, and when it comes back to the front;
// nothing while it is hidden. Two reads can be under way at once: only the answer of the latest one is shown.
import { useEffect, useState } from 'react';
import type { DropIns } from '@s4/runtime';
import type { ReasonCode } from '@s4/schema';

export type DropInsApi = { dropIns(id: string): Promise<DropIns | { error: ReasonCode }> };
export type DropInsRead = DropIns | { error: ReasonCode };
/** How often the list is read again while the page is in front: a session starts and ends with the clock. */
export const REREAD_MS = 60_000;

type Page = { hidden: boolean; addEventListener(t: 'visibilitychange', f: () => void): void; removeEventListener(t: 'visibilitychange', f: () => void): void };
const pageOf = (): Page | undefined => (globalThis as { document?: Page }).document;

/** Reads now, then keeps reading; `got` receives the answer of the latest read only. A read that does not reach the
 *  server keeps what was shown and is tried again at the next turn; a refusal is an answer. Returns how to stop. */
export function followDropIns(read: () => Promise<DropInsRead>, got: (r: DropInsRead) => void, page: Page | undefined = pageOf()): () => void {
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
    if (!page?.hidden) timer = setTimeout(next, REREAD_MS);
  };
  const shown = () => {
    if (page?.hidden) clearTimeout(timer);
    else void next();
  };
  void next();
  page?.addEventListener('visibilitychange', shown);
  return () => {
    on = false;
    clearTimeout(timer);
    page?.removeEventListener('visibilitychange', shown);
  };
}

/** The latest answer of a drop-ins query, kept up to date; null before the first. */
export function useDropIns(api: Partial<DropInsApi>, query: string, tick: unknown): DropInsRead | null {
  const [read, setRead] = useState<DropInsRead | null>(null);
  useEffect(() => {
    if (!api.dropIns) return setRead(null);
    return followDropIns(() => api.dropIns!(query), setRead);
  }, [query, tick]);
  return read;
}
