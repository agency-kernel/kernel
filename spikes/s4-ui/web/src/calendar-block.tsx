// The calendar block on the records API: month, week, day and agenda (a week as a list, the compact view), for any
// entity with a start. The window is fetched with a
// typed range filter on the start field (the list contract), items sit on the days of their wall time in their own
// zone (`zone_field`, e.g. a session's `time_zone`; the reader's zone without one), so a weekly item keeps one entry
// per week across a DST change, and one that runs past midnight shows on each day it spans (`event.end`). An item leads to the route `item_route` names (a drawer, a detail page). The block names no
// entity, field or state: the config gives them, the labels come from the metadata.
import { useState } from 'react';
import { evalArgs, formatValue, getPath, interpolate, readWindow, spanDays, startTypeOf, toneCssVar, toneFor, toneOf, wallOf, type Row, type ToneName } from '@s4/runtime';
import { toHash, useBinding, type NodeProps } from '@s4/runtime/host';
import { useMeta } from './records-blocks.tsx';
import { dayMs, endFilterable, initialView, itemTone, layerParams, shiftAnchor, viewDays, VIEWS, type ColorBy } from './calendar-views.ts';

/** The block's own items, the first layer. */
const MAIN = 'main';
/** A calendar layer: a source of items with its own query, event fields, zone and link, shown unless turned off. */
type Layer = {
  id: string;
  label?: string;
  query: string;
  args?: Record<string, string>;
  event: { title: string; start: string; end?: string };
  zone_field?: string;
  item_route?: { route: string; args?: Record<string, string> };
  default_on?: boolean;
  /** The layer's colour (a tone of the registry; its swatch in the legend), and per item by a field's value. */
  tone?: string;
  color_by?: ColorBy;
  /** A filter the reader chooses (e.g. a holiday layer's `zone`): sent as `f.<field>`; empty is every value; with
   *  `or_empty`, a pick keeps the items with no value too. */
  choose?: { field: string; label?: string; options: string[]; value?: string; or_empty?: boolean };
};
/** A calendar date (`YYYY-MM-DD`), not an instant. */
const isDateOnly = (v: unknown) => typeof v === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(v);
/** Today in the viewer's own zone (`YYYY-MM-DD`). */
const today = () => new Intl.DateTimeFormat('en-CA', { year: 'numeric', month: '2-digit', day: '2-digit' }).format(new Date());
/** A `YYYY-MM-DD` day that exists, else null. */
const validDay = (d: unknown) => (typeof d === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(d) && !Number.isNaN(Date.parse(`${d}T00:00:00Z`)) ? d : null);

export const RecordsCalendar = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const offered = ((p.views as string[] | undefined) ?? ['agenda']).filter((v) => VIEWS.includes(v));
  const views = offered.length ? offered : ['agenda'];
  // The views follow the size class without a remount: a view no longer offered gives way to the one it opens on.
  const [chosen, setView] = useState(() => initialView(views, p.view));
  const view = views.includes(chosen) ? chosen : initialView(views, p.view);
  const [anchor, setAnchor] = useState(() => validDay(ctx.state.calendar_day) ?? validDay((ctx.scope.params as any)?.day) ?? today());
  const weekly = view === 'week' || view === 'agenda';
  const days = viewDays(view, anchor);
  /** A month or week cell's date opens that day in the day view, where the calendar offers one. */
  const openDay = views.includes('day') ? (d: string) => (setAnchor(d), setView('day')) : null;
  const ev = p.event;
  // Layers (B9): the block's own items first, then each extra source (holidays, personal notes...), each shown or
  // hidden by the reader. Every layer is its own query: the compiler prunes a layer whose query the reader may not
  // read, and the server checks each read.
  // The block's own items take their colour per item from `event.color_by` as a layer does (G-PCB-1).
  const layers: Layer[] = [{ id: MAIN, label: p.layer_label ?? p.title, query: p.query, event: ev, zone_field: p.zone_field, item_route: p.item_route, color_by: ev.color_by }, ...((p.layers as Layer[] | undefined) ?? [])];
  const [hidden, setHidden] = useState<ReadonlySet<string>>(() => new Set(layers.filter((l) => l.default_on === false).map((l) => l.id)));
  const meta = useMeta(ctx, p.query);
  // Read by start, with margins for zones and for an item that starts the evening before (`readWindow`). One read per
  // layer, in the document's fixed order. A start field of type `date` is read with dates (G69): on a records API each
  // layer, the block's own items included, waits for its entity's metadata to know the type (no refused first read).
  // the reader's choice per layer that offers one (its `choose`), else the configured value
  const [picks, setPicks] = useState<Record<string, string>>(() => Object.fromEntries(layers.filter((l) => l.choose).map((l) => [l.id, l.choose!.value ?? ''])));
  const metas = layers.map((l) => (l.id === MAIN ? meta : useMeta(ctx, l.query)));
  const records = (ctx.api as any).kind === 'records';
  const reads = layers.map((l, i) => {
    const range = readWindow(days[0], days[days.length - 1], startTypeOf(metas[i], l.event.start));
    // G-PCC-PW16: a layer with an end is read by overlap with the window, its end bound typed as its end field takes it;
    // by its start as before when its list cannot filter on that end (the kernel would refuse the whole read)
    if (l.id !== MAIN && l.event.end && endFilterable(metas[i], l.event.end)) Object.assign(range, { end: { field: l.event.end, from: readWindow(days[0], days[days.length - 1], startTypeOf(metas[i], l.event.end)).from } });
    const props = !metas[i] && records ? {} : l.id === MAIN ? p : { query: l.query, args: l.args };
    return useBinding(props, ctx, { ...layerParams(l.event.start, range, l.choose, picks[l.id]), sort: l.event.start, limit: '200' });
  });
  /** An item's tone: by its `color_by` value, else its layer's. */
  const toneOfItem = (l: Layer, r: Row): ToneName =>
    itemTone(l.color_by, l.color_by ? getPath(r, l.color_by.field) : undefined, toneOf(l.tone), toneFor) as ToneName;
  const loading = reads.some((x) => x.loading);
  // One entry per wall day an item covers in its own zone: its start's day with its start time, then each day it runs
  // on into (`continued`), so a session past midnight shows on both days. An item given as dates only (a closed day,
  // a holiday) has no time and covers its first to its last date.
  const placed = layers.flatMap((l, li) => {
    if (hidden.has(l.id)) return [];
    const zoneOf = (r: Row) => (l.zone_field && r[l.zone_field] ? String(r[l.zone_field]) : undefined);
    return reads[li].res.rows.flatMap((r) => {
      const startV = getPath(r, l.event.start);
      const endV = l.event.end ? getPath(r, l.event.end) : null;
      const allDay = isDateOnly(startV);
      const w = allDay ? { day: String(startV), time: '' } : wallOf(startV, zoneOf(r));
      if (!w) return [];
      const end = allDay ? (isDateOnly(endV) ? { day: String(endV), time: '23:59' } : null) : endV ? wallOf(endV, zoneOf(r)) : null;
      return spanDays(w, end, days[0], days[days.length - 1]).map((day) => ({ r, l, tone: toneOfItem(l, r), key: `${l.id}:${String(r.id)}`, day, time: day === w.day ? w.time : '00:00', continued: !allDay && day !== w.day, allDay }));
    });
  });
  const res = { total: reads.reduce((n, x) => n + Math.max(0, (x.res.total ?? 0) - x.res.rows.length), 0) };
  type Placed = (typeof placed)[number];
  const text = (x: Placed) =>
    x.allDay ? String(getPath(x.r, x.l.event.title) ?? '') : x.continued ? `${getPath(x.r, x.l.event.title) ?? ''} (${ctx.s('calendar.continued', 'continued')})` : `${x.time} ${getPath(x.r, x.l.event.title) ?? ''}`;
  const routeOf = (x: Placed) => (x.l.item_route ? toHash(x.l.item_route.route, evalArgs(x.l.item_route.args, { ...ctx.scope, row: x.r })) : undefined);
  const onDay = (d: string) =>
    placed.filter((x) => x.day === d).sort((a, b) => Number(b.allDay) - Number(a.allDay) || Number(b.continued) - Number(a.continued) || a.time.localeCompare(b.time));
  const shift = (n: number) => setAnchor(shiftAnchor(view, anchor, n));
  const month = anchor.slice(0, 7);
  const stateLabel = (r: Row) => {
    const f = meta?.status_field;
    return f ? (meta?.states.find((s) => s.value === r[f])?.label ?? String(r[f] ?? '')) : '';
  };
  return (
    <section className="block calendar records-calendar" data-node={node.id} data-view={view} aria-busy={loading || undefined}>
      {p.title && <h2>{p.title}</h2>}
      {layers.length > 1 && (
        <div role="group" aria-label={ctx.s('calendar.layers', 'Shown')} className="cal-layers" data-layers>
          {layers.map((l) => (
            <span key={l.id} className="cal-layer" data-layer={l.id}>
              <label className="ff-choice">
                <input
                  type="checkbox"
                  checked={!hidden.has(l.id)}
                  onChange={(e) => setHidden((h) => {
                    const n = new Set(h);
                    if (e.target.checked) n.delete(l.id);
                    else n.add(l.id);
                    return n;
                  })}
                />
                {/* the legend: the layer's colour, from its tone's token */}
                <span className="cal-swatch" aria-hidden="true" data-tone={toneOf(l.tone)} style={{ background: toneCssVar(toneOf(l.tone)) }} />
                {l.label ?? l.id}
              </label>
              {l.choose && (
                <select
                  aria-label={l.choose.label ?? `${l.label ?? l.id}: ${l.choose.field}`}
                  value={picks[l.id] ?? ''}
                  disabled={hidden.has(l.id)}
                  onChange={(e) => setPicks((c) => ({ ...c, [l.id]: e.target.value }))}
                >
                  <option value="">{ctx.s('table.all', 'All')}</option>
                  {l.choose.options.map((o) => (
                    <option key={o} value={o}>
                      {o}
                    </option>
                  ))}
                </select>
              )}
            </span>
          ))}
        </div>
      )}
      <div className="cal-bar">
        <div role="group" aria-label={ctx.s('calendar.view')} className="seg">
          {views.map((v) => (
            <button key={v} type="button" aria-pressed={v === view} onClick={() => setView(v)}>
              {ctx.s(`calendar.${v}`)}
            </button>
          ))}
        </div>
        <div className="seg">
          <button type="button" onClick={() => shift(-1)}>
            {ctx.s('calendar.prev', 'Previous')}
          </button>
          <button type="button" onClick={() => setAnchor(today())}>
            {ctx.s('calendar.today', 'Today')}
          </button>
          <button type="button" onClick={() => shift(1)}>
            {ctx.s('calendar.next', 'Next')}
          </button>
        </div>
      </div>
      <p className="cal-title" aria-live="polite">
        {view === 'day'
          ? new Intl.DateTimeFormat(ctx.locale, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' }).format(dayMs(anchor))
          : weekly
          ? `${formatValue(days[0], 'date', ctx.locale)} – ${formatValue(days[6], 'date', ctx.locale)}`
          : new Intl.DateTimeFormat(ctx.locale, { month: 'long', year: 'numeric', timeZone: 'UTC' }).format(dayMs(`${month}-01`))}
      </p>
      {(view === 'agenda' || view === 'day') && !loading && !placed.some((x) => days.includes(x.day)) && <p className="meta cal-empty">{ctx.s('calendar.empty', 'No items in this range.')}</p>}
      {view === 'agenda' ? (
        <ol className="cal-agenda-list">
          {days.map((d) => {
            const here = onDay(d);
            if (!here.length) return null;
            return (
              <li key={d} className="cal-day" data-day={d}>
                <h3>{formatValue(d, 'date', ctx.locale)}</h3>
                <ul>
                  {here.map((x) => (
                    <li key={x.key}>
                      <a className="cal-event" data-row={String(x.r.id)} data-layer={x.l.id} data-tone={x.tone} style={{ borderInlineStartColor: toneCssVar(x.tone) }} data-continued={x.continued || undefined} data-all-day={x.allDay || undefined} title={x.l.id === MAIN ? stateLabel(x.r) : undefined} href={routeOf(x)}>
                        {text(x)}
                      </a>
                    </li>
                  ))}
                </ul>
              </li>
            );
          })}
        </ol>
      ) : (
      <div className={view === 'day' ? 'cal-grid cal-one-day' : `cal-grid cal-${view}`} role="list">
        {days.map((d) => {
          const here = onDay(d);
          return (
            <div key={d} role="listitem" className="cal-cell" data-day={d} data-out={(view === 'month' && d.slice(0, 7) !== month) || undefined} aria-label={formatValue(d, 'date', ctx.locale)}>
              {openDay && view !== 'day' ? (
                <button type="button" className="cal-date cal-open-day" onClick={() => openDay(d)} aria-label={interpolate(ctx.s('calendar.show_day', 'Show {day}'), { day: formatValue(d, 'date', ctx.locale) })}>
                  {formatValue(d, 'date', ctx.locale)}
                </button>
              ) : (
                <div className="cal-date" aria-hidden="true">
                  {formatValue(d, 'date', ctx.locale)}
                </div>
              )}
              <ul>
                {here.map((x) => {
                  const { r } = x;
                  const label = text(x);
                  const href = routeOf(x);
                  const attrs = { className: 'cal-event', style: { borderInlineStartColor: toneCssVar(x.tone) }, 'data-tone': x.tone, 'data-row': String(r.id), 'data-layer': x.l.id, 'data-continued': x.continued || undefined, 'data-all-day': x.allDay || undefined, title: x.l.id === MAIN ? stateLabel(r) : undefined };
                  return <li key={x.key}>{href ? <a {...attrs} href={href}>{label}</a> : <span {...attrs}>{label}</span>}</li>;
                })}
              </ul>
            </div>
          );
        })}
      </div>
      )}
      {res.total > 0 && <p className="meta">{ctx.s('calendar.more', 'Not every item in this range is shown.')}</p>}
    </section>
  );
};
