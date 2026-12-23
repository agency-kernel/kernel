// Why a picker offers nothing yet: a parent is still empty (the picker is then disabled), or the text is too short.
import { interpolate, type EntityMeta } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { sourceOf, tooShort, waitingFor } from './logic.ts';

export function pickerHint(m: unknown, meta: EntityMeta | null | undefined, values: Record<string, unknown>, q: string, ctx: RenderCtx): { text: string; waiting: boolean } | undefined {
  const s = sourceOf(m);
  const on = waitingFor(s, values);
  if (on.length) {
    const names = on.map((n) => meta?.fields.find((f) => f.name === n)?.label ?? n).join(', ');
    return { text: interpolate(ctx.s('picker.first', 'Choose first: {label}'), { label: names }), waiting: true };
  }
  if (!tooShort(s, q)) return undefined;
  return { text: interpolate(ctx.s('picker.min_length', 'Type at least {count} letters'), { count: String(s?.search?.min_length) }), waiting: false };
}
