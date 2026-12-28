// The rows a repeat draws (web and native), kept from one render to the next (`drawnRows`).
import { useRef } from 'react';
import type { Row } from './api.ts';
import type { RenderCtx } from './host.tsx';
import { drawnRows, type HeldRows, type RepeatNode } from './repeat.ts';

export function useRepeatRows(ctx: RenderCtx): (node: RepeatNode) => { key: string; row: Row }[] {
  const held = useRef<HeldRows>({ visit: '', rows: {}, forms: {} });
  const visit = JSON.stringify([ctx.doc.tenant, ctx.doc.page, ctx.scope.params]);
  return (node) => drawnRows(held.current, visit, node, ctx.data[node.source], !!ctx.pageLoading);
}
