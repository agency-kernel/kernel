// A list's rows as a phone reads them (ds-paging-phone): the first page, the next one as the reader nears the end, and
// all of them again after a command or a pull to refresh, the rows staying on the screen meanwhile.
import { useEffect, useRef, useState } from 'react';
import type { RecordsApi } from '@s4/runtime';
import { readTick, type RenderCtx } from '@s4/runtime/host';
import { recordsRequest, UNREACHABLE } from '../blocks/kit.tsx';
import { NONE, passing, readOn, type Rows } from './long-list.ts';
import type { Left } from './NearRows.tsx';
import { usePageScroll } from './PageScroll.tsx';

/** What a list is left with, for the way back from a record: its controls, its rows, and the row on the screen. */
export type Place = { q: string; filters: Record<string, string>; sort: string; pf: string; view: string; key: string; held: Rows; heights: Map<string, number>; left: Left | null };
const EMPTY = (): Place => ({ q: '', filters: {}, sort: '', pf: '', view: '', key: '', held: NONE, heights: new Map(), left: null });

// Kept as long as the records door they were read through, so another person, agency or language starts with none.
const places = new WeakMap<object, Map<string, Place>>();
/** The place of one list of one page, kept while the app runs. It goes by what narrows the list, not by the address: a
 *  record opened over the list is in the address too, and the way back from it is to the same list. Before a record
 *  that narrows the list is read, the address says which one it is. */
export function placeOf(p: Record<string, any>, ctx: RenderCtx, list: string): Place {
  let of = places.get(ctx.api);
  if (!of) places.set(ctx.api, (of = new Map()));
  const key = JSON.stringify([ctx.doc.page, list, recordsRequest(p, ctx)?.args ?? ctx.scope.params]);
  let place = of.get(key);
  if (!place) of.set(key, (place = EMPTY()));
  return place;
}

export type LongList = Rows & { loading: boolean; more: () => void; retry: () => void };

/** `extra`: the list's controls; null while the list is not read this way. `max`: the most rows of one read. */
export function useLongList(p: Record<string, any>, ctx: RenderCtx, extra: Record<string, string> | null, size: number, max: number, place: Place): LongList {
  const req = extra ? recordsRequest(p, ctx, extra) : null;
  const key = JSON.stringify([req, size]);
  const page = usePageScroll();
  const [st, setSt] = useState<{ key: string; held: Rows }>(() => ({ key: place.key, held: place.held }));
  const held = st.key === key ? st.held : NONE;
  const [busy, setBusy] = useState(true);
  // the last read started: an earlier one that answers late changes nothing
  const turn = useRef(0);
  // what the list holds now, null while it is read: a place measured a moment ago may still ask to read on the list before
  const now = useRef<typeof st | null>(null);
  const read = (from: Rows, want: number, all: boolean) => {
    if (!req) return;
    const mine = ++turn.current;
    now.current = null;
    setBusy(true);
    const one = (offset: number, limit: number) =>
      (ctx.api as RecordsApi).query(req.q, { ...req.args, offset: String(offset), limit: String(limit) }).catch(() => ({ ...NONE, error: UNREACHABLE }));
    const done = readOn(one, from, want, max, () => mine === turn.current).then((got) => {
      if (mine !== turn.current) return;
      // rows read again that failed: the ones on the screen stay, with the error under them
      const next = all && got.error && passing(got.error) && held.rows.length > 0 ? { ...held, error: got.error, stale: true } : got;
      // another filter, search or sort is another list: the place in the last one is not one of it
      if (place.key !== key) place.left = null;
      Object.assign(place, { key, held: next });
      setSt((now.current = { key, held: next }));
      setBusy(false);
    });
    page?.reading(done);
  };
  const again = () => read(NONE, Math.max(size, held.rows.length), true);
  useEffect(() => {
    again();
    return () => {
      turn.current += 1;
      now.current = null;
    };
  }, [key, readTick(ctx)]);
  return {
    ...held,
    loading: !!req && (busy || st.key !== key),
    more: () => now.current === st && !held.end && !held.error && held.rows.length > 0 && read(held, held.rows.length + size, false),
    retry: () => (held.rows.length > 0 && !held.stale ? read(held, held.rows.length + size, false) : again()),
  };
}
