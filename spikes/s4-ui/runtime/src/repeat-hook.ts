// The rows a repeat draws (web and native), kept from one render to the next (`drawnRows`), and what its forms hold.
import { useEffect, useMemo, useRef, useSyncExternalStore } from 'react';
import type { Row } from './api.ts';
import type { RenderCtx } from './host.tsx';
import { pageSizes, type Paging } from './pager.ts';
import { distinctFields, drawnRows, heldValues, placed, placeOf, repeatValues, type HeldForm, type HeldRows, type RepeatNode, type RepeatValues } from './repeat.ts';

export function useRepeatRows(ctx: RenderCtx): (node: RepeatNode) => { key: string; row: Row }[] {
  const held = useRef<HeldRows>({ visit: '', rows: {}, forms: {} });
  const values = useRef(new Map<string, RepeatValues>());
  const visit = JSON.stringify([ctx.doc.tenant, ctx.doc.page, ctx.scope.params]);
  return (node) => {
    const own = values.current.get(node.id) ?? repeatValues();
    values.current.set(node.id, own);
    return drawnRows(held.current, visit, node, ctx.data[node.source], !!ctx.pageLoading).map(({ key, row }) => ({ key, row: placed(row, { key, values: own }) }));
  };
}

/** A form of a repeat tells the others what its `distinct_in_repeat` fields hold, for as long as it is drawn. */
export function useToldValues(ctx: RenderCtx, form: string, of: HeldForm): void {
  const place = distinctFields(of.layout).length ? placeOf(ctx.scope) : null;
  const now = JSON.stringify(heldValues(of));
  useEffect(() => place?.values.tell(form, place.key, JSON.parse(now)), [place?.values, place?.key, form, now]);
  useEffect(() => () => place?.values.tell(form, place.key, null), [place?.values, place?.key, form]);
}

/** A picker's read, with room for the `taken` its list then leaves out: the server filters by the ids to read, never by
 *  those not to, so the page asked is as much longer (the server holds it to its largest page). */
export function withRoom(args: Record<string, string> | null, taken: number, ctx: RenderCtx, query: string, paging: Paging | undefined): Record<string, string> | null {
  if (!args || !taken) return args;
  const own = args.limit ?? (ctx.api as any).queries?.[query]?.args?.limit;
  return { ...args, limit: String(pageSizes(own ? Number(own) : undefined, paging, '').size + taken) };
}

const nothing = () => () => {};
/** What the other rows hold in the field of `f`: what its picker leaves out. */
export function useTaken(ctx: RenderCtx, form: string | undefined, f: any): string[] {
  const place = form !== undefined && f?.picker?.distinct_in_repeat ? placeOf(ctx.scope) : null;
  const read = () => JSON.stringify(place ? place.values.others(form!, place.key, f.field) : []);
  const taken = useSyncExternalStore(place?.values.subscribe ?? nothing, read, read);
  return useMemo(() => JSON.parse(taken) as string[], [taken]);
}
