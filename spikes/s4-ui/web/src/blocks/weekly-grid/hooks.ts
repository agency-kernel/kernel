// `weekly-grid@1`'s data hook, shared by the web and native renderers: the entity meta, the rows as windows by day,
// the grid's days and times, and the two writes (create a window, run the remove command on one) through the
// records API, after which the page re-reads. Which writes are offered is the server's answer (list and row flags).
import { evalArgs, interpolate, type RecordsApi, type Row } from '@s4/runtime';
import { useBinding, type RenderCtx } from '@s4/runtime/host';
import { useEntityMeta } from '../filter-panel/hooks.ts';
import { createBody, slots, today, windowsByDay, type GridFields, type Window } from './logic.ts';

export function useGrid(node: any, ctx: RenderCtx) {
  const p = node.props;
  const f: GridFields | undefined = p.fields;
  const meta = useEntityMeta(ctx, p.query);
  // A grid is one party's windows (`args: { f.party_id: ... }`): while a filter arg binds to nothing (a person with no
  // linked user yet, say), nothing is read and nothing can be added. An empty filter would otherwise list every
  // window the reader may see, and a create would send no party.
  const unbound = Object.entries(evalArgs(p.args, ctx.scope))
    .filter(([k, v]) => k.startsWith('f.') && v === '')
    .map(([k]) => k.slice(2));
  const { res, loading } = useBinding(unbound.length ? {} : p, ctx);
  const unboundLabels = unbound.map((n) => meta?.fields.find((x) => x.name === n)?.label ?? n);
  const dayMeta = f ? meta?.fields.find((x) => x.name === f.day) : undefined;
  const ok = !!f && !!dayMeta && [f.start, f.end].every((n) => meta?.fields.some((x) => x.name === n && x.type === 'int'));
  const options = dayMeta?.options ?? [];
  const days: { value: string; label: string }[] = (p.days ?? options.map((o) => o.value)).map((d: string) => options.find((o) => o.value === d)).filter(Boolean);
  const step: number = p.step ?? 30;
  const times = slots(p.hours?.from ?? 8, p.hours?.to ?? 20, step);
  const byDay = ok ? windowsByDay(res.rows as Row[], f!, days.map((d) => d.value)) : {};
  const reason = (code: string, params: Record<string, string>) => interpolate(ctx.s(`reason.${code}`, meta?.messages?.[`reason.${code}`] ?? code), params);
  const api = ctx.api as RecordsApi;
  const add = async (day: string, start: number, end: number) => {
    const values = evalArgs(p.create?.values, { ...ctx.scope, today: today() });
    const r = await api.command(p.create.command, {}, createBody(f!, values, day, start, end));
    ctx.refresh?.();
    return r.ok ? null : reason(r.error.code, r.error.params);
  };
  const remove = async (w: Window) => {
    const r = await api.command(p.remove.command, { id: w.id }, {});
    ctx.refresh?.();
    return r.ok ? null : reason(r.error.code, r.error.params);
  };
  // Writes follow the server's answers, not only the document: the product app compiles every block in (no
  // compile-time access answers), so a reader who may not create gets no Add (the list's `can.create`), and a window
  // is removable only where its row says the remove command is the reader's (`_can`). The server refuses either way.
  const listCan = (res as { can?: Record<string, boolean> }).can ?? {};
  const canAdd = !unbound.length && !!p.create?.command && listCan[p.create.command] === true;
  const removable = new Set(
    p.remove?.command ? (res.rows as Row[]).filter((r) => r.can?.[p.remove.command] === true).map((r) => String(r.id)) : [],
  );
  const canRemoveWindow = (w: Window) => removable.has(w.id);
  return { unbound: unboundLabels, ok, loading, days, step, times, byDay, canAdd, canRemove: removable.size > 0, canRemoveWindow, add, remove };
}

