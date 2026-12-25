// `bulk-bar@1` state shared by both renderers: the target's entity (from its query), the selection, running an
// action as a bulk job and its summary. After a job the selection is cleared and the page re-reads.
import { useEffect, useRef, useState } from 'react';
import { interpolate, type BulkJob, type EntityMeta, type RecordsApi } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { selectionKey } from '@s4/schema';
import { runJob } from './client.ts';
import { bulkTargeted, itemsOf, pageState, selectionOf, selectionValue, summary, toggle, toggleAll } from './logic.ts';
export { selectionScope } from './logic.ts';

function targetQuery(root: unknown, id: string): string | undefined {
  let q: string | undefined;
  const visit = (n: any) => {
    if (!n || typeof n !== 'object' || q) return;
    if (n.type === 'block' && n.id === id && typeof n.props?.query === 'string') q = n.props.query;
    for (const v of Object.values(n)) (Array.isArray(v) ? v : [v]).forEach(visit);
  };
  visit(root);
  return q;
}

export function useBulkBar(node: any, ctx: RenderCtx) {
  const p = node.props;
  const table: string = p.targets?.[0] ?? '';
  const api = ctx.api as RecordsApi;
  const q = targetQuery(ctx.doc.root, table);
  const entity: string | undefined = api.kind === 'records' && q ? api.queries[q]?.entity : undefined;
  const [meta, setMeta] = useState<EntityMeta | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [result, setResult] = useState<{ command: string; job?: BulkJob; error?: string } | null>(null);
  useEffect(() => {
    let on = true;
    if (entity) api.meta(entity).then((m) => on && setMeta(m));
    return () => {
      on = false;
    };
  // a refused meta is not kept: the page's Retry (ctx.tick) asks again; a kept one costs no request (rev6 #223)
  }, [entity, ctx.tick]);
  const ids = selectionOf(ctx.state, table);
  const reason = (code: string, params: Record<string, string> = {}) => interpolate(ctx.s(`reason.${code}`, meta?.messages?.[`reason.${code}`] ?? code), params);
  const labelOf = (a: any) => a.label ?? meta?.commands?.[String(a.command).split('.')[1]]?.label ?? a.command;
  const run = async (a: any) => {
    const items = itemsOf(ids);
    if (!entity || !items?.length) return;
    const [, command] = String(a.command).split('.');
    setBusy(a.command);
    setResult(null);
    const r = await runJob(api, entity, command, items, { onProgress: (job) => setResult({ command: a.command, job }) });
    setBusy(null);
    if (!r.ok) return setResult({ command: a.command, error: reason(r.error.code, r.error.params) });
    setResult({ command: a.command, job: r.job });
    ctx.setState?.(selectionKey(table), null);
    ctx.refresh?.();
  };
  return { entity, ids, busy, result, run, labelOf, reason, summary: result?.job ? summary(result.job) : null, tooMany: itemsOf(ids) === null };
}

/** A table's selection column (G-PCW-5): drawn only when a bulk bar on the page targets it; the selected ids live in
 * page state (`selection:<table>`), kept across pages of the list, so the bar reads them and clears them after a job.
 * A change of `scope` (the search and filters, `selectionScope`) clears them: no action reaches a row out of sight. */
export function useSelection(ctx: RenderCtx, table: string, page: readonly string[], scope: string) {
  const on = !!ctx.setState && bulkTargeted(ctx.doc.root, table);
  const ids = selectionOf(ctx.state, table);
  const put = (next: string[]) => ctx.setState?.(selectionKey(table), selectionValue(next));
  const was = useRef(scope);
  useEffect(() => {
    if (was.current === scope) return;
    was.current = scope;
    if (on && ids.length > 0) put([]);
  }, [scope]);
  return {
    on,
    has: (id: string) => ids.includes(id),
    all: pageState(ids, page),
    set: (id: string, v: boolean) => put(toggle(ids, id, v)),
    setAll: (v: boolean) => put(toggleAll(ids, page, v)),
  };
}
