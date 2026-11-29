// The calendar block on the records API: month, week and agenda (a week as a list, the compact view), for any
// entity with a start. The window is fetched with a
// typed range filter on the start field (the list contract), items sit on the day of their wall time in their own
// zone (`zone_field`, e.g. a session's `time_zone`; the reader's zone without one), so a weekly item keeps one entry
// per week across a DST change. An item leads to the route `item_route` names (a drawer, a detail page). The block names no
// entity, field or state: the config gives them, the labels come from the metadata.
import { useState } from 'react';
import { evalArgs, formatValue, getPath, type Row } from '@s4/runtime';
import { toHash, useBinding, type NodeProps } from '@s4/runtime/host';
import { useMeta } from './records-blocks.tsx';

const DAY = 86_400_000;
const VIEWS = ['month', 'week', 'agenda'];
const isoDay = (ms: number) => new Date(ms).toISOString().slice(0, 10);
/** Today in the viewer's own zone (`YYYY-MM-DD`). */
const today = () => new Intl.DateTimeFormat('en-CA', { year: 'numeric', month: '2-digit', day: '2-digit' }).format(new Date());
/** A `YYYY-MM-DD` day that exists, else null. */
const validDay = (d: unknown) => (typeof d === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(d) && !Number.isNaN(Date.parse(`${d}T00:00:00Z`)) ? d : null);
const dayMs = (d: string) => Date.parse(`${d}T00:00:00Z`);
/** Monday on or before a day. */
const monday = (d: string) => dayMs(d) - ((new Date(dayMs(d)).getUTCDay() + 6) % 7) * DAY;

/** Wall date and time (`YYYY-MM-DD`, `HH:mm`) of an instant in a zone, else in the reader's zone; null for a value
 *  that is no instant. A zone the browser does not know falls back to the reader's. */
function wall(v: unknown, zone?: string): { day: string; time: string } | null {
  const d = new Date(String(v));
  if (Number.isNaN(d.getTime())) return null;
  const fmt = (timeZone?: string) =>
    new Intl.DateTimeFormat('en-US', { timeZone, hourCycle: 'h23', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' });
  let f: Intl.DateTimeFormat;
  try {
    f = fmt(zone);
  } catch {
    f = fmt(undefined);
  }
  const p = Object.fromEntries(f.formatToParts(d).map((x) => [x.type, x.value]));
  return { day: `${p.year}-${p.month}-${p.day}`, time: `${p.hour}:${p.minute}` };
}

export const RecordsCalendar = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const offered = ((p.views as string[] | undefined) ?? ['agenda']).filter((v) => VIEWS.includes(v));
  const views = offered.length ? offered : ['agenda'];
  // The views follow the size class without a remount: a view no longer offered gives way to the first one.
  const [chosen, setView] = useState(views[0]);
  const view = views.includes(chosen) ? chosen : views[0];
  const [anchor, setAnchor] = useState(() => validDay(ctx.state.calendar_day) ?? validDay((ctx.scope.params as any)?.day) ?? today());
  const weekly = view !== 'month';
  const first = weekly ? monday(anchor) : monday(`${anchor.slice(0, 7)}-01`);
  const days = Array.from({ length: weekly ? 7 : 42 }, (_, i) => isoDay(first + i * DAY));
  const ev = p.event;
  // One day of margin on each side: a wall date in a zone ahead of or behind UTC.
  const filter = JSON.stringify({ field: ev.start, op: 'range', from: new Date(first - DAY).toISOString(), to: new Date(dayMs(days[days.length - 1]) + 2 * DAY).toISOString() });
  const meta = useMeta(ctx, p.query);
  const { res, loading } = useBinding(p, ctx, { filter, sort: ev.start, limit: '200' });
  const zoneOf = (r: Row) => (p.zone_field && r[p.zone_field] ? String(r[p.zone_field]) : undefined);
  const placed = res.rows.flatMap((r) => {
    const w = wall(getPath(r, ev.start), zoneOf(r));
    return w ? [{ r, ...w }] : [];
  });
  const shift = (n: number) => {
    const a = new Date(dayMs(anchor));
    if (weekly) a.setUTCDate(a.getUTCDate() + 7 * n);
    else a.setUTCMonth(a.getUTCMonth() + n, 1);
    setAnchor(isoDay(a.getTime()));
  };
  const month = anchor.slice(0, 7);
  const stateLabel = (r: Row) => {
    const f = meta?.status_field;
    return f ? (meta?.states.find((s) => s.value === r[f])?.label ?? String(r[f] ?? '')) : '';
  };
  return (
    <section className="block calendar records-calendar" data-node={node.id} data-view={view} aria-busy={loading || undefined}>
      {p.title && <h2>{p.title}</h2>}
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
        {weekly
          ? `${formatValue(days[0], 'date', ctx.locale)} – ${formatValue(days[6], 'date', ctx.locale)}`
          : new Intl.DateTimeFormat(ctx.locale, { month: 'long', year: 'numeric', timeZone: 'UTC' }).format(dayMs(`${month}-01`))}
      </p>
      {view === 'agenda' && !loading && !placed.some((x) => days.includes(x.day)) && <p className="meta cal-empty">{ctx.s('calendar.empty', 'No items in this range.')}</p>}
      {view === 'agenda' ? (
        <ol className="cal-agenda-list">
          {days.map((d) => {
            const here = placed.filter((x) => x.day === d).sort((a, b) => a.time.localeCompare(b.time));
            if (!here.length) return null;
            return (
              <li key={d} className="cal-day" data-day={d}>
                <h3>{formatValue(d, 'date', ctx.locale)}</h3>
                <ul>
                  {here.map(({ r, time }) => (
                    <li key={String(r.id)}>
                      <a className="cal-event" data-row={String(r.id)} title={stateLabel(r)} href={p.item_route ? toHash(p.item_route.route, evalArgs(p.item_route.args, { ...ctx.scope, row: r })) : undefined}>
                        {`${time} ${getPath(r, ev.title) ?? ''}`}
                      </a>
                    </li>
                  ))}
                </ul>
              </li>
            );
          })}
        </ol>
      ) : (
      <div className={`cal-grid cal-${view}`} role="list">
        {days.map((d) => {
          const here = placed.filter((x) => x.day === d).sort((a, b) => a.time.localeCompare(b.time));
          return (
            <div key={d} role="listitem" className="cal-cell" data-day={d} data-out={(view === 'month' && d.slice(0, 7) !== month) || undefined} aria-label={formatValue(d, 'date', ctx.locale)}>
              <div className="cal-date" aria-hidden="true">
                {formatValue(d, 'date', ctx.locale)}
              </div>
              <ul>
                {here.map(({ r, time }) => {
                  const label = `${time} ${getPath(r, ev.title) ?? ''}`;
                  return (
                    <li key={String(r.id)}>
                      {p.item_route ? (
                        <a className="cal-event" data-row={String(r.id)} title={stateLabel(r)} href={toHash(p.item_route.route, evalArgs(p.item_route.args, { ...ctx.scope, row: r }))}>
                          {label}
                        </a>
                      ) : (
                        <span className="cal-event" data-row={String(r.id)} title={stateLabel(r)}>
                          {label}
                        </span>
                      )}
                    </li>
                  );
                })}
              </ul>
            </div>
          );
        })}
      </div>
      )}
      {(res.total ?? 0) > res.rows.length && <p className="meta">{ctx.s('calendar.more', 'Not every item in this range is shown.')}</p>}
    </section>
  );
};
