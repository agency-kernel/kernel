// `chart@1` on the web: bars (one row per category, side by side or stacked, or columns), a line or a donut, with a
// legend (top left; bottom centre on a compact screen). The category axis is hidden unless asked: a category's name,
// its count per series and its total show in a tooltip on hover or focus, and in each row's accessible name.
import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import { useChart } from './hooks.ts';
import { donutArcs, linePoints, maxValue, pct, slicesOf, subtitleText, visibleChart, type Category, type Chart, type ChartProp } from './logic.ts';
import './styles.css';

const num = (ctx: RenderCtx, n: number) => new Intl.NumberFormat(ctx.locale || 'en').format(n);

/** A category's accessible name: its name, each series' count (said of one not narrowed by every filter), the total. */
function rowLabel(ctx: RenderCtx, c: Category, chart: Chart): string {
  const note = (on?: true) => (on ? ` ${ctx.s('chart.series.unnarrowed', '(not narrowed by every filter)')}` : '');
  const many = chart.counts.length > 1;
  const parts = many ? chart.counts.map((s, i) => `${s.label} ${num(ctx, c.values[i])}${note(s.unnarrowed)}`) : [];
  return [c.label, ...parts, `${ctx.s('chart.total', 'Total')} ${num(ctx, c.total)}${many ? '' : note(chart.counts[0]?.unnarrowed)}`].join(', ');
}

/** Puts a tooltip under its row, or over it where the window ends first, and never outside the window. It is fixed to
 *  the window, so it takes no room in the page: one that grew the page at its foot moved the row from under the pointer. */
function place(tip: HTMLElement): void {
  const row = tip.parentElement!.getBoundingClientRect();
  const { clientWidth, clientHeight } = document.documentElement;
  const gap = parseFloat(getComputedStyle(tip).marginTop);
  const [width, height] = [tip.offsetWidth, tip.offsetHeight + 2 * gap];
  const top = row.bottom + height <= clientHeight ? row.bottom : row.top - height;
  tip.style.top = `${Math.max(0, Math.min(top, clientHeight - height))}px`;
  tip.style.left = `${Math.max(0, Math.min(row.left, clientWidth - width))}px`;
}

function Tip({ ctx, c, chart }: { ctx: RenderCtx; c: Category; chart: Chart }) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const now = () => place(box.current!);
    now();
    window.addEventListener('scroll', now, true); // whatever scrolls under it
    window.addEventListener('resize', now);
    return () => (window.removeEventListener('scroll', now, true), window.removeEventListener('resize', now));
  }, [c, chart]);
  return (
    <div ref={box} role="tooltip" className="chart-tip">
      <strong>{c.label}</strong>
      {chart.counts.map((s, i) => (
        <span key={i} className="chart-tip-row">
          <i className="chart-swatch" style={{ background: s.color }} aria-hidden="true" />
          {s.label}: {num(ctx, c.values[i])}
          <Unnarrowed ctx={ctx} on={s.unnarrowed} />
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

/** G-PCL-34: beside a series that leaves a control's field out, what it is not narrowed by. */
function Unnarrowed({ ctx, on }: { ctx: RenderCtx; on?: true }) {
  // a space before it, so a screen reader says the series' name and this apart
  return on ? (
    <>
      {' '}
      <span className="chart-unnarrowed">{ctx.s('chart.series.unnarrowed', '(not narrowed by every filter)')}</span>
    </>
  ) : null;
}

function Legend({ ctx, items, on, toggle }: { ctx: RenderCtx; items: { label: string; color: string; value?: number; unnarrowed?: true }[]; on?: boolean[]; toggle?: (i: number) => void }) {
  // toggles (G-PCA2-4): each series a pressed button; a series off keeps its place, greyed, and can come back
  if (toggle)
    return (
      <ul className="chart-legend" aria-label={ctx.s('chart.legend', 'Legend')}>
        {items.map((x, i) => (
          <li key={i}>
            <button type="button" className="chart-toggle" aria-pressed={on?.[i] !== false} onClick={() => toggle(i)}>
              <i className="chart-swatch" style={{ background: x.color, opacity: on?.[i] === false ? 0.3 : undefined }} aria-hidden="true" />
              {x.label}
              <Unnarrowed ctx={ctx} on={x.unnarrowed} />
            </button>
          </li>
        ))}
      </ul>
    );
  return (
    <ul className="chart-legend" aria-label={ctx.s('chart.legend', 'Legend')}>
      {items.map((x, i) => (
        <li key={i}>
          <i className="chart-swatch" style={{ background: x.color }} aria-hidden="true" />
          {x.label}
          {x.value !== undefined ? ` ${num(ctx, x.value)}` : ''}
          <Unnarrowed ctx={ctx} on={x.unnarrowed} />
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

function Empty({ ctx, p }: { ctx: RenderCtx; p: ChartProp }) {
  return (
    <div role="status" className="chart-note chart-empty">
      <p>{p.empty?.title ?? ctx.s('chart.empty', 'Nothing to show yet.')}</p>
      {p.empty?.hint && <p className="chart-hint">{p.empty.hint}</p>}
    </div>
  );
}

export function ChartBlock({ node, ctx }: NodeProps) {
  const p = node.props as ChartProp & { title?: string };
  const data = useChart(p, node.id, ctx);
  const [on, setOn] = useState<boolean[]>([]);
  const title = p.title;
  let body: ReactNode = null;
  let legend: ReactNode = null;
  let subtitle: string | null = null;
  if (data.status === 'error') body = <p role="alert" className="chart-note">{p.error ?? ctx.s('chart.error', 'This chart could not be loaded.')}</p>;
  else if (data.status === 'ready' && !data.chart.categories.length) body = <Empty ctx={ctx} p={p} />;
  else if (data.status === 'ready') {
    const toggles = p.toggles === true && data.chart.counts.length > 1;
    const chart = toggles && on.includes(false) ? visibleChart(data.reads, data.counts, on, { top: p.top, locale: ctx.locale, names: data.names, only: data.chart.categories.map((c) => c.key) }) : data.chart;
    const kind = p.kind ?? 'bar';
    if (!chart.categories.length) body = <Empty ctx={ctx} p={p} />;
    else if (kind === 'donut') body = <Donut ctx={ctx} chart={chart} />;
    else body = kind === 'line' ? <Line ctx={ctx} chart={chart} /> : <Bars p={p} ctx={ctx} chart={chart} />;
    if (chart.categories.length) subtitle = subtitleText(p.subtitle, chart.categories.length, ctx.locale);
    if (kind === 'donut' && !toggles) legend = chart.categories.length ? <Legend ctx={ctx} items={slicesOf(chart)} /> : null;
    else legend = <Legend ctx={ctx} items={data.chart.counts} on={on} toggle={toggles ? (i) => setOn((o) => data.chart.counts.map((_, j) => (j === i ? o[j] === false : o[j] !== false))) : undefined} />;
    // a one-series donut's legend names its categories: the series' note goes under it (G-PCL-34)
    if (kind === 'donut' && chart.counts.length === 1 && chart.counts[0].unnarrowed && legend)
      legend = (
        <>
          {legend}
          <p className="chart-unnarrowed">{ctx.s('chart.series.unnarrowed', '(not narrowed by every filter)')}</p>
        </>
      );
  }
  return (
    <section className="block chart" data-node={node.id} data-kind={p.kind ?? 'bar'} data-compact={ctx.sizeClass === 'compact' || undefined} aria-label={title ?? ctx.s('chart.title', 'Chart')} aria-busy={data.status === 'loading' || undefined}>
      {title && <h2 className="chart-title">{title}</h2>}
      {subtitle && <p className="chart-subtitle">{subtitle}</p>}
      {legend}
      {body}
    </section>
  );
}
