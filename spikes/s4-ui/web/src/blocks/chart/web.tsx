// `chart@1` on the web: bars (one row per category, side by side or stacked, or columns), a line or a donut, with a
// legend (top left; bottom centre on a compact screen). The category axis is hidden unless asked: a category's name,
// its count per series and its total show in a tooltip on hover or focus, and in each row's accessible name.
import { useState, type ReactNode } from 'react';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import { useChart } from './hooks.ts';
import { donutArcs, linePoints, maxValue, pct, slicesOf, type Category, type Chart, type ChartProp } from './logic.ts';
import './styles.css';

const num = (ctx: RenderCtx, n: number) => new Intl.NumberFormat(ctx.locale || 'en').format(n);

/** A category's accessible name: its name, each series' count, the total. */
function rowLabel(ctx: RenderCtx, c: Category, chart: Chart): string {
  const parts = chart.counts.length > 1 ? chart.counts.map((s, i) => `${s.label} ${num(ctx, c.values[i])}`) : [];
  return [c.label, ...parts, `${ctx.s('chart.total', 'Total')} ${num(ctx, c.total)}`].join(', ');
}

function Tip({ ctx, c, chart }: { ctx: RenderCtx; c: Category; chart: Chart }) {
  return (
    <div role="tooltip" className="chart-tip">
      <strong>{c.label}</strong>
      {chart.counts.map((s, i) => (
        <span key={i} className="chart-tip-row">
          <i className="chart-swatch" style={{ background: s.color }} aria-hidden="true" />
          {s.label}: {num(ctx, c.values[i])}
        </span>
      ))}
      {chart.counts.length > 1 && (
        <span className="chart-tip-row">
          {ctx.s('chart.total', 'Total')}: {num(ctx, c.total)}
        </span>
      )}
    </div>
  );
}

function Legend({ ctx, items }: { ctx: RenderCtx; items: { label: string; color: string; value?: number }[] }) {
  return (
    <ul className="chart-legend" aria-label={ctx.s('chart.legend', 'Legend')}>
      {items.map((x, i) => (
        <li key={i}>
          <i className="chart-swatch" style={{ background: x.color }} aria-hidden="true" />
          {x.label}
          {x.value !== undefined ? ` ${num(ctx, x.value)}` : ''}
        </li>
      ))}
    </ul>
  );
}

/** One focusable item per category that shows its tooltip on hover or focus. */
function useTip(): [number | null, (i: number) => Record<string, unknown>] {
  const [tip, setTip] = useState<number | null>(null);
  return [
    tip,
    (i) => ({
      tabIndex: 0,
      onMouseEnter: () => setTip(i),
      onMouseLeave: () => setTip((t) => (t === i ? null : t)),
      onFocus: () => setTip(i),
      onBlur: () => setTip((t) => (t === i ? null : t)),
    }),
  ];
}

function Bars({ p, ctx, chart }: { p: ChartProp; ctx: RenderCtx; chart: Chart }) {
  const [tip, on] = useTip();
  const stacked = p.kind === 'stacked_bar';
  const max = stacked ? chart.max : maxValue(chart);
  const vertical = p.orientation === 'vertical';
  return (
    <ol className="chart-bars" data-orientation={vertical ? 'vertical' : 'horizontal'} data-stacked={stacked || undefined}>
      {chart.categories.map((c, i) => (
        <li key={c.key} className="chart-row" data-key={c.key} aria-label={rowLabel(ctx, c, chart)} {...on(i)}>
          {p.category_axis && <span className="chart-cat">{c.label}</span>}
          <span className="chart-track">
            {stacked ? (
              <span className="chart-stack" style={{ [vertical ? 'height' : 'width']: pct(c.total, max) }}>
                {c.values.map((v, s) => (v > 0 ? <span key={s} className="chart-seg" data-count={s} style={{ flexGrow: v, background: chart.counts[s].color }} /> : null))}
              </span>
            ) : (
              c.values.map((v, s) => <span key={s} className="chart-bar" data-count={s} style={{ [vertical ? 'height' : 'width']: pct(v, max), background: chart.counts[s].color }} />)
            )}
          </span>
          {p.totals !== false && <span className="chart-total">{num(ctx, c.total)}</span>}
          {tip === i && <Tip ctx={ctx} c={c} chart={chart} />}
        </li>
      ))}
    </ol>
  );
}

const W = 100;
const H = 50;

function Line({ ctx, chart }: { ctx: RenderCtx; chart: Chart }) {
  const [tip, on] = useTip();
  const max = maxValue(chart);
  return (
    <div className="chart-line">
      <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" aria-hidden="true">
        {chart.counts.map((s, i) => (
          <polyline key={i} data-count={i} points={linePoints(chart.categories.map((c) => c.values[i]), max, W, H)} fill="none" stroke={s.color} strokeWidth={2} vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
        ))}
      </svg>
      <ol className="chart-cols">
        {chart.categories.map((c, i) => (
          <li key={c.key} className="chart-row" data-key={c.key} aria-label={rowLabel(ctx, c, chart)} {...on(i)}>
            {tip === i && <Tip ctx={ctx} c={c} chart={chart} />}
          </li>
        ))}
      </ol>
    </div>
  );
}

function Donut({ ctx, chart }: { ctx: RenderCtx; chart: Chart }) {
  const slices = slicesOf(chart);
  // r = 100 / 2π: the circumference is 100, so a slice's dash is its percentage
  const arcs = donutArcs(slices.map((s) => s.value), 100);
  const total = slices.reduce((a, s) => a + s.value, 0);
  return (
    <div className="chart-donut">
      <svg viewBox="0 0 42 42" role="img" aria-label={slices.map((s) => `${s.label} ${num(ctx, s.value)}`).join(', ')}>
        {slices.map((s, i) =>
          s.value > 0 ? (
            <circle key={i} data-slice={i} cx="21" cy="21" r="15.9155" fill="none" stroke={s.color} strokeWidth="6" strokeDasharray={`${arcs[i].dash} ${100 - arcs[i].dash}`} strokeDashoffset={25 + arcs[i].offset}>
              <title>{`${s.label}: ${num(ctx, s.value)}`}</title>
            </circle>
          ) : null,
        )}
        <text x="21" y="21" textAnchor="middle" dominantBaseline="central" className="chart-donut-total">
          {num(ctx, total)}
        </text>
      </svg>
    </div>
  );
}

export function ChartBlock({ node, ctx }: NodeProps) {
  const p = node.props as ChartProp & { title?: string };
  const data = useChart(p, node.id, ctx);
  const title = p.title;
  let body: ReactNode = null;
  let legend: ReactNode = null;
  if (data.status === 'error') body = <p role="alert" className="chart-note">{ctx.s('chart.error', 'This chart could not be loaded.')}</p>;
  else if (data.status === 'ready' && !data.chart.categories.length) body = <p role="status" className="chart-note">{ctx.s('chart.empty', 'Nothing to show yet.')}</p>;
  else if (data.status === 'ready') {
    const chart = data.chart;
    const kind = p.kind ?? 'bar';
    if (kind === 'donut') {
      body = <Donut ctx={ctx} chart={chart} />;
      legend = <Legend ctx={ctx} items={slicesOf(chart)} />;
    } else {
      body = kind === 'line' ? <Line ctx={ctx} chart={chart} /> : <Bars p={p} ctx={ctx} chart={chart} />;
      legend = <Legend ctx={ctx} items={chart.counts} />;
    }
  }
  return (
    <section className="block chart" data-node={node.id} data-kind={p.kind ?? 'bar'} data-compact={ctx.sizeClass === 'compact' || undefined} aria-label={title ?? ctx.s('chart.title', 'Chart')} aria-busy={data.status === 'loading' || undefined}>
      {title && <h2 className="chart-title">{title}</h2>}
      {legend}
      {body}
    </section>
  );
}
