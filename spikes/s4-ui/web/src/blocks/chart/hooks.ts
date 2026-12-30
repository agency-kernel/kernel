// `chart@1` data: every series' grouped count read at once, then (when the chart names its categories through a list
// query) the names of the top categories only. A refused or failed read makes the whole chart an error: a chart that
// silently drops a series would show wrong proportions.
import { useEffect, useState } from 'react';
import { evalArgs, tableFilter, type RecordsApi } from '@s4/runtime';
import type { ReasonCode } from '@s4/schema';
import { readTick, type RenderCtx } from '@s4/runtime/host';
import { chartOf, namesFilter, seriesReads, type Chart, type ChartProp, type SeriesRead } from './logic.ts';

/** Ready: the chart, and what it was drawn from (the reads, their counts, the category names and keys), so the
 *  renderer can redraw it with some series off without reading again. */
export type ChartData =
  | { status: 'loading' }
  | { status: 'error'; error?: ReasonCode }
  | { status: 'ready'; chart: Chart; reads: SeriesRead[]; counts: Record<string, number>[]; names?: Record<string, string> };

export function useChart(p: ChartProp, nodeId: string, ctx: RenderCtx): ChartData {
  // a filter bar or panel over the chart, and a `timeframe@1` (f-stats-period): every series follows them
  const filter: string = tableFilter(ctx.state, nodeId);
  const reads = seriesReads(p, (a) => evalArgs(a, ctx.scope), filter);
  const key = JSON.stringify([reads, p.top, p.categories, readTick(ctx), ctx.locale]);
  const [st, setSt] = useState<{ key: string; data: ChartData } | null>(null);
  useEffect(() => {
    let on = true;
    const api = ctx.api as RecordsApi;
    (async (): Promise<ChartData> => {
      const res = await Promise.all(reads.map((r) => api.query(r.query, r.args)));
      const bad = res.find((r) => r.error || !r.groups);
      if (bad) return { status: 'error', error: bad.error };
      const counts = res.map((r, i) => r.groups?.[reads[i].by] ?? {});
      let chart = chartOf(reads, counts, { top: p.top, locale: ctx.locale });
      let names: Record<string, string> | undefined;
      const c = p.categories;
      if (c && chart.categories.length) {
        const value = c.value ?? 'id';
        const label = c.label ?? 'name';
        const keys = chart.categories.map((x) => x.key);
        const r = await api.query(c.query, { filter: namesFilter(value, keys), limit: String(keys.length) });
        // names are a nicety: without them the chart still shows (each category under its value)
        names = {};
        for (const row of r.error ? [] : r.rows) if (row[value] != null && row[label] != null) names[String(row[value])] = String(row[label]);
        chart = chartOf(reads, counts, { top: p.top, locale: ctx.locale, names, only: keys });
      }
      return { status: 'ready', chart, reads, counts, names };
    })()
      .catch((): ChartData => ({ status: 'error' }))
      .then((data) => on && setSt({ key, data }));
    return () => {
      on = false;
    };
  }, [key]);
  return st?.key === key ? st.data : { status: 'loading' };
}
