// `timeframe@1` logic shared by the web and native renderers (and the tiles that compare): the choices as segmented
// options, and a tile's change from the period before as text. The terms themselves are the runtime's
// (`timeframeState`, `previousFilter`), so the page state is set before any target reads.
import { DEFAULT_TIMEFRAMES, interpolate, timeframeKey, type TimeframeChoice } from '@s4/runtime';
import type { SegOption } from '../segmented/logic.ts';

type Strings = { s: (key: string, fallback?: string) => string };

/** A choice's label: the span's own (`filter.span.*`), a counted span with its days, or all time. */
export function choiceLabel(ctx: Strings, c: TimeframeChoice): string {
  if (typeof c === 'string') return c === 'all' ? ctx.s('timeframe.all', 'All time') : ctx.s(`filter.span.${c}`, c);
  return interpolate(ctx.s(`filter.panel.${c.span}`, c.span === 'last_days' ? 'Last {n} days' : 'Next {n} days'), { n: String(c.n) });
}

/** The choices as the segmented row shows them. */
export function choiceOptions(ctx: Strings, spans: TimeframeChoice[] | undefined): SegOption[] {
  return (spans ?? DEFAULT_TIMEFRAMES).map((c) => ({ value: timeframeKey(c), label: choiceLabel(ctx, c) }));
}

/** A tile's change, as read aloud and shown: "▲ 25% on the period before". */
export function trendText(ctx: Strings, t: { dir: 'up' | 'down' | 'flat'; pct: number }): string {
  const arrow = t.dir === 'up' ? '▲' : t.dir === 'down' ? '▼' : '=';
  const fallback = t.dir === 'flat' ? 'same as the one before' : '{pct}% on the one before';
  return `${arrow} ${interpolate(ctx.s(`tile.trend.${t.dir}`, fallback), { pct: String(Math.abs(t.pct)) })}`;
}
