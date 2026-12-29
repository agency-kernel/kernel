// `chart@1`, platform-free: which query and args each series reads, how the grouped counts become categories (top N by
// total, a stable order), and the geometry of a donut and a line. The renderers only draw what this returns.
import { andFilters, renameFilterFields, toneCssVar, toneOf, type ToneName } from '@s4/runtime';

export const DEFAULT_TOP = 10;
export const MAX_TOP = 50;
export const MAX_SERIES = 8;

export type SeriesProp = { label: string; query?: string; args?: Record<string, string>; by?: string; fields?: Record<string, string | null>; tone?: string; opacity?: number };
export type Plural = string | { one: string; other: string };
export type ChartProp = {
  query: string;
  args?: Record<string, string>;
  by: string;
  kind?: 'bar' | 'stacked_bar' | 'line' | 'donut';
  orientation?: 'horizontal' | 'vertical';
  counts: SeriesProp[];
  top?: number;
  categories?: { query: string; value?: string; label?: string };
  category_axis?: boolean;
  totals?: boolean;
  subtitle?: Plural;
  empty?: { title: string; hint?: string };
  error?: string;
  toggles?: boolean;
};

/** One series as read: its query, the args sent (the chart's, the series', the field to group by, the controls'
 *  filter), the field its counts come back under, its label and tone. */
export type SeriesRead = { query: string; args: Record<string, string>; by: string; label: string; tone: ToneName; opacity?: number; unnarrowed?: true };

/** The reads of a chart's series (at most MAX_SERIES). `evalArgs` turns arg expressions into values; `filter` is the
 *  wire filter a control set for this chart (ANDed with any fixed one, never replacing it), sent to each series under
 *  its own field names (`fields`, G-PCL-33: a series of another entity than the control's). */
export function seriesReads(p: ChartProp, evalArgs: (a: Record<string, string> | undefined) => Record<string, string>, controls = ''): SeriesRead[] {
  return (p.counts ?? []).slice(0, MAX_SERIES).map((s, i) => {
    const by = s.by ?? p.by;
    const fixed = { ...evalArgs(p.args), ...evalArgs(s.args) };
    const filter = renameFilterFields(controls, s.fields);
    const f = andFilters(fixed.filter, filter || undefined);
    const args: Record<string, string> = { ...fixed, by };
    if (f) args.filter = f;
    else delete args.filter;
    const read: SeriesRead = { query: s.query ?? p.query, args, by, label: s.label, tone: toneOf(s.tone ?? `category.${(i % 8) + 1}`) };
    const o = typeof s.opacity === 'number' && Number.isFinite(s.opacity) ? Math.min(1, Math.max(0.1, s.opacity)) : undefined;
    if (o !== undefined && o < 1) read.opacity = o;
    // G-PCL-34: a series that leaves a control's field out (mapped to null) is not narrowed by it, which its legend says
    if (Object.values(s.fields ?? {}).some((x) => x === null)) read.unnarrowed = true;
    return read;
  });
}

export type Category = { key: string; label: string; values: number[]; total: number };
export type Chart = { categories: Category[]; max: number; counts: { label: string; tone: ToneName; color: string; opacity?: number; total: number; unnarrowed?: true }[] };

/** Categories from the grouped counts of each series (`counts[i]`: value -> count of series i): every value any
 *  series has, its per-series counts (0 where a series has none) and total; the `top` largest totals, ties by name
 *  (in `locale`), then by value, so the order never depends on the server's. `names`: value -> shown name; `only`:
 *  the categories already chosen (named after the cut, the same ones stay). */
export function chartOf(reads: SeriesRead[], counts: Record<string, number>[], opts: { top?: number; names?: Record<string, string>; locale?: string; only?: string[] } = {}): Chart {
  const keys = new Set<string>();
  for (const c of counts) for (const k of Object.keys(c ?? {})) if (!opts.only || opts.only.includes(k)) keys.add(k);
  const names = opts.names ?? {};
  const all: Category[] = [...keys].map((key) => {
    const values = reads.map((_, i) => {
      const n = Number(counts[i]?.[key] ?? 0);
      return Number.isFinite(n) && n > 0 ? n : 0;
    });
    return { key, label: Object.hasOwn(names, key) ? names[key] : key, values, total: values.reduce((a, b) => a + b, 0) };
  });
  const coll = new Intl.Collator(opts.locale || 'en');
  all.sort((a, b) => b.total - a.total || coll.compare(a.label, b.label) || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
  const top = Math.min(Math.max(1, Math.floor(opts.top ?? DEFAULT_TOP)), MAX_TOP);
  const categories = all.filter((c) => c.total > 0).slice(0, top);
  const counted = reads.map((r, i) => ({ label: r.label, tone: r.tone, color: seriesColor(r), ...(r.opacity !== undefined ? { opacity: r.opacity } : {}), ...(r.unnarrowed ? { unnarrowed: true as const } : {}), total: categories.reduce((a, c) => a + c.values[i], 0) }));
  return { categories, max: categories.reduce((m, c) => Math.max(m, c.total), 0), counts: counted };
}

/** A series' colour: its tone's token, mixed with transparency at its opacity (a lighter shade over the card). */
export function seriesColor(r: { tone: ToneName; opacity?: number }): string {
  const c = toneCssVar(r.tone);
  return r.opacity === undefined ? c : `color-mix(in srgb, ${c} ${Math.round(r.opacity * 100)}%, transparent)`;
}

/** The chart with only the series `on` (G-PCA2-4 toggles): the same categories (`only`), re-ordered and cut by the
 *  totals of the series left, a series off neither drawn nor counted. All on: the chart itself. */
export function visibleChart(reads: SeriesRead[], counts: Record<string, number>[], on: boolean[], opts: { top?: number; names?: Record<string, string>; locale?: string; only?: string[] }): Chart {
  const keep = reads.map((_, i) => on[i] !== false);
  return chartOf(reads.filter((_, i) => keep[i]), counts.filter((_, i) => keep[i]), opts);
}

/** A subtitle's text for `count` categories: `{ one, other }` by the count, `{count}` filled in. */
export function subtitleText(s: Plural | undefined, count: number, locale: string): string | null {
  if (s === undefined) return null;
  const t = typeof s === 'string' ? s : new Intl.PluralRules(locale || 'en').select(count) === 'one' ? s.one : s.other;
  return t.replaceAll('{count}', new Intl.NumberFormat(locale || 'en').format(count));
}

/** The largest single count of any series (side-by-side bars and lines scale to it, stacked bars to the total). */
export function maxValue(c: Chart): number {
  return c.categories.reduce((m, x) => Math.max(m, ...x.values), 0);
}

/** A share of `max` as a CSS percentage (0 for an empty scale), rounded to 0.01 %. */
export function pct(v: number, max: number): string {
  return `${max > 0 ? Math.round((v / max) * 10000) / 100 : 0}%`;
}

/** Donut slices: one per series (its total) when there are several series, else one per category. */
export function slicesOf(c: Chart): { label: string; value: number; color: string; tone: ToneName; unnarrowed?: true }[] {
  // a series' slice keeps its mark (G-PCL-34): its legend entry says it is not narrowed by every filter
  if (c.counts.length > 1) return c.counts.map((s) => ({ label: s.label, value: s.total, color: s.color, tone: s.tone, ...(s.unnarrowed ? { unnarrowed: true as const } : {}) }));
  const s = c.counts[0];
  return c.categories.map((x, i) => {
    const tone = c.categories.length > 1 ? toneOf(`category.${(i % 8) + 1}`) : s.tone;
    return { label: x.label, value: x.values[0], color: toneCssVar(tone), tone };
  });
}

/** Each slice as a stroke dash over a circle of circumference `circ`: its length and its offset (clockwise from 12). */
export function donutArcs(values: number[], circ: number): { dash: number; offset: number }[] {
  const sum = values.reduce((a, b) => a + b, 0);
  let at = 0;
  return values.map((v) => {
    const dash = sum > 0 ? (v / sum) * circ : 0;
    const arc = { dash, offset: -at };
    at += dash;
    return arc;
  });
}

/** The points of one series' line in a `w` x `h` box: categories evenly spaced, 0 at the bottom. */
export function linePoints(values: number[], max: number, w: number, h: number): string {
  const n = values.length;
  return values.map((v, i) => `${n > 1 ? Math.round((i / (n - 1)) * w * 100) / 100 : w / 2},${Math.round((h - (max > 0 ? (v / max) * h : 0)) * 100) / 100}`).join(' ');
}

/** The categories' names to read: the `in` filter over the top keys, for a categories list query. */
export function namesFilter(field: string, keys: string[]): string {
  return JSON.stringify({ field, op: 'in', values: keys });
}
