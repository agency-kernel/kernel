// Why a picker offers nothing yet: a parent is still empty (the picker is then disabled), or the text is too short.
import { interpolate, type EntityMeta } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { everyFilter, lackedBy, sourceOf, tooShort, waitingFor } from './logic.ts';

/** `every`: a bulk action's picked rows (G-PCW-57); a row without a parent the list needs is said so, nothing chosen. */
export function pickerHint(m: unknown, meta: EntityMeta | null | undefined, values: Record<string, unknown>, q: string, ctx: RenderCtx, every?: readonly Record<string, unknown>[]): { text: string; waiting: boolean } | undefined {
  const s = sourceOf(m);
  const on = every ? lackedBy(s, values, every) : waitingFor(s, values);
  if (on.length) {
    const names = on.map((n) => meta?.fields.find((f) => f.name === n)?.label ?? n).join(', ');
    if (every) return { text: interpolate(ctx.s('picker.rows_lack', 'Some picked rows have no {label}'), { label: names }), waiting: true };
    return { text: interpolate(ctx.s('picker.first', 'Choose first: {label}'), { label: names }), waiting: true };
  }
  // every row has its parents, yet one of them fits nothing (a value its map does not name)
  if (every && s && everyFilter(s, values, every, null) === null) return { text: ctx.s('picker.rows_none', 'Nothing fits every picked row'), waiting: true };
  if (!tooShort(s, q)) return undefined;
  return { text: interpolate(ctx.s('picker.min_length', 'Type at least {count} letters'), { count: String(s?.search?.min_length) }), waiting: false };
}
