// `bulk-bar@1` state shared by both renderers: the target's entity (from its query), the selection, running an
// action as a bulk job and its summary. After a job the selection is cleared and the page re-reads.
import { useEffect, useRef, useState } from 'react';
import { bothTimes, celBool, commandOf, evalArgs, formFieldMeta, interpolate, localDay, type BulkJob, type EntityMeta, type FieldMeta, type RecordsApi } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { rowsKey, selectionKey, versionsKey } from '@s4/schema';
import { runJob } from './client.ts';
import { actionItems, actionKeys, callAsked, callJob, callValues, bulkRowRules, bulkTargeted, concerned, leftOutText, rowsOf, rowsValue, type PickedRow, fixedValues, itemsOf, pageState, readPicked, selectionOf, selectionValue, summary, toggle, toggleAll, versionsOf, versionsValue } from './logic.ts';

/** One value an action asks for, as its form draws it: a command's input or a field of the entity (G-PCW-40). */
/** G-PCW-50: `picker` chooses a reference as a form's ref-picker does (`m`, the field as the form describes it);
 *  `multiline` writes a text over several lines. */
/** G-PCW-57: `every` (`picker.rows: every`): a list that depends on a field of each row offers what fits every picked
 *  row, read from the table's query. */
export type Asked = { field: string; label: string; type: string; required: boolean; options: { value: string; label: string }[]; picker?: { query: string; placeholder?: string }; multiline?: boolean; m?: FieldMeta; every?: boolean; start?: boolean };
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
  const [result, setResult] = useState<{ command: string; job?: BulkJob; error?: string; left?: { id: string; name: string }[] } | null>(null);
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
  const keys = actionKeys(node.props.actions ?? []);
  const keyOf = (a: any): string => keys[(node.props.actions ?? []).indexOf(a)] ?? (a.update ? 'update' : String(a.call ?? a.command));
  /** What `a` asks, typed from the meta: a command's declared input, or a field for an update; a call's from its own
   *  input (G-PCW-66). */
  const asks = (a: any): Asked[] =>
    (a.ask ?? []).map((x: any) => {
      // a call takes no picker (ui.bulk.picker_not_a_ref): its ask is typed from its input alone
      if (a.call) {
        const c = callAsked(ctx.doc.calls?.[a.call]?.input.find((i) => i.name === x.field), String(a.call), ctx.s);
        return { field: x.field, label: x.label ?? c.label ?? x.field, type: c.type, required: x.required ?? c.required, options: c.options, ...(c.start !== undefined ? { start: c.start } : {}), ...(x.multiline ? { multiline: true } : {}) };
      }
      const m: any = a.update ? meta?.fields.find((f) => f.name === x.field) : commandOf(meta, String(a.command))?.inputs?.find((i) => i.name === x.field);
      const fm = a.update ? (m as FieldMeta | undefined) : formFieldMeta(meta, String(a.command), x.field);
      return { field: x.field, label: x.label ?? m?.label ?? x.field, type: String(m?.type ?? 'text'), required: x.required ?? m?.required ?? false, options: m?.options ?? [], ...(x.picker ? { picker: x.picker, m: fm } : {}), ...(x.multiline ? { multiline: true } : {}), ...(x.picker?.rows === 'every' ? { every: true } : {}) };
    });
  const fixed = (a: any) => fixedValues(a.values, localDay(new Date(), meta?.times?.zone));
  /** The picked rows, read through the table's own query (G-PCW-57). */
  const readRows = () => readPicked((args) => (q ? api.query(q, args) : Promise.resolve({ rows: [], error: { code: 'internal.error' } })), ids);
  // G-PCW-51: the picked rows an action concerns (its `show_if` over each, with the page scope) and those it leaves out
  const concernedOf = (a: any) => concerned(a, ids, rowsOf(ctx.state, table), (expr, row) => celBool(expr, { ...ctx.scope, row }));
  const run = async (a: any, answers: Record<string, unknown> = {}) => {
    if (!entity) return;
    const values = { ...fixed(a), ...answers };
    if (a.call) return runCall(a, callValues(asks(a), values));
    const of = concernedOf(a);
    const items = actionItems(of.run, a, values, versionsOf(ctx.state, table));
    if (!items || ('missing' in items)) return items && setResult({ command: keyOf(a), error: ctx.s('bulk.no_version', 'Some picked rows are no longer on the list: pick them again.') });
    if (!items.length) return;
    const command = a.update ? 'update' : String(a.command).split('.')[1];
    setBusy(keyOf(a));
    setResult(null);
    const r = await runJob(api, entity, command, items, { onProgress: (job) => setResult({ command: keyOf(a), job, left: of.left }) });
    setBusy(null);
    if (!r.ok) return setResult({ command: keyOf(a), error: reason(r.error.code, r.error.params) });
    setResult({ command: keyOf(a), job: r.job, left: of.left });
    done();
  };
  const done = () => {
    ctx.setState?.(selectionKey(table), null);
    ctx.setState?.(versionsKey(table), null);
    ctx.setState?.(rowsKey(table), null);
    ctx.refresh?.();
  };
  /** G-PCW-53: the picked rows its rule holds for as the route's `ids`, each judged by the route as its single form. */
  const runCall = async (a: any, values: Record<string, unknown>) => {
    const of = concernedOf(a);
    const decl = ctx.doc.calls?.[a.call];
    if (!decl || !of.run.length || itemsOf(of.run) === null) return;
    setBusy(keyOf(a));
    setResult(null);
    const r = await api.call(a.call, decl, evalArgs(a.args, ctx.scope), { ...values, ids: of.run });
    setBusy(null);
    if (!r.ok) return setResult({ command: keyOf(a), error: reason(r.errors[0]?.code ?? 'internal.error', r.errors[0]?.params) });
    setResult({ command: keyOf(a), job: callJob(of.run, a.call, r.body), left: of.left });
    done();
  };
  /** G-PCW-33: what a row's call left out (the dates whose slot was taken), in the reader's words. */
  const leftOut = (at: readonly string[]) => leftOutText(at, ctx.locale, bothTimes(ctx.doc), ctx.s);
  return { entity, ids, busy, result, run, labelOf, keyOf, asks, fixed, readRows, meta, reason, concernedOf, leftOut, summary: result?.job ? summary(result.job) : null, tooMany: itemsOf(ids) === null };
}

/** G-PCW-57: while action `a` is open and asks a list by row, the picked rows it depends on, read again whenever the
 *  selection changes; `drop` takes back what was chosen for another selection first. A read for an earlier selection or
 *  action is never kept. Null while they are read. */
export function useEveryRows(b: ReturnType<typeof useBulkBar>, a: any, drop: () => void): { rows?: Record<string, unknown>[]; error?: string } | null {
  const [st, setSt] = useState<{ key: string; rows?: Record<string, unknown>[]; error?: string } | null>(null);
  const want = !!a && b.asks(a).some((x) => x.every);
  const key = `${b.keyOf(a ?? {})}|${b.ids.join(',')}`;
  useEffect(() => {
    if (!want) return setSt(null);
    let on = true;
    drop();
    setSt({ key });
    b.readRows().then((r) => on && setSt({ key, ...('error' in r ? { error: b.reason(r.error.code, r.error.params) } : { rows: r.rows }) }));
    return () => {
      on = false;
    };
  }, [want, key]);
  return want && st?.key === key ? st : null;
}

/** A table's selection column (G-PCW-5): drawn only when a bulk bar on the page targets it; the selected ids live in
 * page state (`selection:<table>`), kept across pages of the list, so the bar reads them and clears them after a job.
 * A change of `scope` (the search and filters, `selectionScope`) clears them: no action reaches a row out of sight. */
export function useSelection(ctx: RenderCtx, table: string, rows: readonly { id: string; version?: unknown; row?: Record<string, unknown>; name?: string }[], scope: string) {
  const on = !!ctx.setState && bulkTargeted(ctx.doc.root, table);
  const ids = selectionOf(ctx.state, table);
  const page = rows.map((r) => r.id);
  // each picked row keeps the version it was seen at (an update sends it: G-PCW-40)
  const seen = Object.fromEntries(rows.flatMap((r) => (Number.isInteger(r.version) ? [[r.id, r.version as number]] : [])));
  const put = (next: string[]) => ctx.setState?.(selectionKey(table), selectionValue(next));
  // G-PCW-51: and the row itself, with its name, while an action reads it (`show_if`)
  const rules = on && bulkRowRules(ctx.doc.root, table);
  const snaps: Record<string, PickedRow> = rules ? Object.fromEntries(rows.flatMap((r) => (r.row ? [[r.id, { row: r.row, name: r.name || r.id }]] : []))) : {};
  const keep = (next: string[]) => (put(next), ctx.setState?.(versionsKey(table), versionsValue(next, versionsOf(ctx.state, table), seen)), rules && ctx.setState?.(rowsKey(table), rowsValue(next, rowsOf(ctx.state, table), snaps)));
  // a picked row on the page is judged as it is shown now: each read of the list takes its row again (one picked on
  // another page keeps its snapshot). Its version stays the one it was picked at, so an update still refuses a change
  // the person did not pick it with.
  const fresh = rules ? rowsValue(ids, rowsOf(ctx.state, table), snaps) : null;
  useEffect(() => {
    if (rules && ids.length > 0 && fresh !== (ctx.state?.[rowsKey(table)] ?? null)) ctx.setState?.(rowsKey(table), fresh);
  }, [fresh]); // eslint-disable-line react-hooks/exhaustive-deps
  const was = useRef(scope);
  useEffect(() => {
    if (was.current === scope) return;
    was.current = scope;
    if (on && ids.length > 0) put([]); // the versions left are of no picked row: never sent
  }, [scope]);
  return {
    on,
    has: (id: string) => ids.includes(id),
    all: pageState(ids, page),
    set: (id: string, v: boolean) => keep(toggle(ids, id, v)),
    setAll: (v: boolean) => keep(toggleAll(ids, page, v)),
  };
}
