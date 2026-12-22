// G-UIK-1: form section layout, shared by the web form and its tests (no React here).

/** The grid columns a field takes: its `span`, never more than its group's columns; none when it takes one. */
export function fieldSpan(span: unknown, columns: number): number | undefined {
  if (typeof span !== 'number' || !Number.isInteger(span) || span < 2) return undefined;
  const n = Math.min(span, Math.max(1, columns));
  return n > 1 ? n : undefined;
}

/** Whether a form group draws as a section card (`variant: card`). */
export const isCard = (g: { variant?: unknown }) => g.variant === 'card';
