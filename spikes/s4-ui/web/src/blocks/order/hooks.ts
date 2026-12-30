// `order@1`'s data hook, shared by the web and native renderers: the entity meta, the rows as items in their order,
// whether the reader may reorder (the edit command present, every row editable, the order field an int the list
// holds whole), the highlighted row, and the move: the list is shown in its new order at once, only the changed rows
// are written (in order, each with its version), and the page re-reads. The block reads the list itself, sorted by the
// order field, up to ORDER_MAX_ROWS rows, and offers handles only when it holds every sibling (`total` equal to the
// rows read): a value written next to a row it never saw could land in the wrong place (REV-2 F1). A refusal in the
// middle of a renumbering writes the old values back to the rows already changed, newest first (REV-2 F2).
import { useEffect, useRef, useState } from 'react';
import { evalArgs, interpolate, type RecordsApi, type Row } from '@s4/runtime';
import { useBinding, type RenderCtx } from '@s4/runtime/host';
import { ORDER_MAX_ROWS } from '@s4/schema';
import { useEntityMeta } from '../filter-panel/hooks.ts';
import { editBody, itemsOf, move, orderField, plan, rangeOf, written, type Change, type Item, type OrderFields } from './logic.ts';

export function useOrder(node: any, ctx: RenderCtx) {
  const p = node.props;
  const f: OrderFields | undefined = p.fields;
  const meta = useEntityMeta(ctx, p.query);
  // the whole list, in its order (a query's own fixed args still apply; these are the block's list controls)
  const { res, loading } = useBinding(p, ctx, f ? { limit: String(ORDER_MAX_ROWS), sort: orderField(f) } : undefined);
  const orderMeta = f ? meta?.fields.find((x) => x.name === orderField(f) && x.type === 'int') : undefined;
  const ok = !!f && !!orderMeta;
  const rows = (res.rows ?? []) as Row[];
  const read = ok ? itemsOf(rows, f!) : [];
  // the list as last moved, until the page's re-read answers (the one after the last move: an earlier one is behind)
  const [shown, setShown] = useState<Item[] | null>(null);
  const saving = useRef(false);
  useEffect(() => (saving.current ? undefined : setShown(null)), [res.rows]);
  const items = shown ?? read;
  const command: string | undefined = p.edit?.command;
  const whole = typeof res.total === 'number' && res.total === rows.length && !res.more;
  const canMove = ok && !!command && whole && read.length === rows.length && read.length > 1 && read.length <= ORDER_MAX_ROWS && rows.every((r) => r.can?.[command] !== false);
  const highlight = p.highlight ? evalArgs({ h: p.highlight }, ctx.scope).h : '';
  const reason = (code: string, params: Record<string, string>) => interpolate(ctx.s(`reason.${code}`, meta?.messages?.[`reason.${code}`] ?? code), params);
  const api = ctx.api as RecordsApi;
  /** Moves the item at `from` to `to`; answers a refusal's text, or null once every changed row is written. */
  const moveTo = async (from: number, to: number): Promise<string | null> => {
    if (!canMove) return null;
    const after = move(items, from, to);
    if (after === items) return null;
    const changes = plan(after, items[from].id, rangeOf(orderMeta?.rules));
    if (changes === null) return ctx.s('order.full', 'This list has no room for that order.');
    setShown(after);
    saving.current = true;
    const done: { id: string; old: number; version?: number }[] = [];
    const now: Change[] = [];
    for (const c of changes) {
      const r = await api.command(command!, { id: c.id }, editBody(f!, c));
      if (!r.ok) {
        // put back what this move already wrote, so the stored order is the one before it
        for (const d of done.reverse()) await api.command(command!, { id: d.id }, editBody(f!, { id: d.id, order: d.old, version: d.version }));
        saving.current = false;
        setShown(null);
        ctx.refresh?.();
        return reason(r.error.code, r.error.params);
      }
      const v = r.record?.version;
      const version = Number.isInteger(v) ? { version: v as number } : {};
      done.push({ id: c.id, old: items.find((x) => x.id === c.id)!.order, ...version });
      now.push({ id: c.id, order: c.order, ...version });
    }
    saving.current = false;
    setShown(written(after, now));
    ctx.refresh?.();
    return null;
  };
  return { ok, loading, items, canMove, highlight, moveTo };
}
