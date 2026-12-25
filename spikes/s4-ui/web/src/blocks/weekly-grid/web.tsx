// `weekly-grid@1` on the web: a table of days (columns) by times (rows). A window shows as its covered cells; pick an
// empty cell (and, for a longer window, a second one in the same day) then Add; pick a window then Remove. Each write
// goes through the records API and the page re-reads. Without create/remove (not configured, pruned, or not the
// reader's by the server's answer: the list's `can.create`, each row's flags) the grid is read-only. A field the entity does not serve, or rows that are not whole windows, render nothing.
import { useState } from 'react';
import { interpolate } from '@s4/runtime';
import { useHoldPopups, type NodeProps } from '@s4/runtime/host';
import { useGrid } from './hooks.ts';
import { covering, hhmm, overlaps, rangeOf, type Window } from './logic.ts';
import './styles.css';

type Pick = { kind: 'new'; day: string; a: number; b: number } | { kind: 'window'; w: Window } | null;

export function WeeklyGrid({ node, ctx }: NodeProps) {
  const g = useGrid(node, ctx);
  const [pick, setPick] = useState<Pick>(null);
  useHoldPopups(pick !== null); // ADR 036: no popup over unsaved input
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const title: string = node.props.title ?? ctx.s('weekly.title', 'Weekly times');
  if (g.unbound.length)
    return (
      <section className="block weekly-grid" data-node={node.id} data-unbound aria-label={title}>
        <h2>{title}</h2>
        <p role="note">{interpolate(node.props.unbound ?? ctx.s('weekly.unbound', 'Set {field} first: the times are kept per {field}.'), { field: g.unbound.join(', ') })}</p>
      </section>
    );
  if (!g.ok || !g.days.length) return null;
  const dayLabel = (d: string) => g.days.find((x) => x.value === d)?.label ?? d;
  const range = pick?.kind === 'new' ? rangeOf(pick.a, pick.b, g.step) : null;
  const clash = pick?.kind === 'new' && range ? overlaps(g.byDay[pick.day], range.start, range.end) : false;
  const click = (day: string, m: number) => {
    setError('');
    const w = covering(g.byDay[day], m, g.step);
    if (w) return setPick(g.canRemoveWindow(w) ? { kind: 'window', w } : null);
    if (!g.canAdd) return;
    if (pick?.kind === 'new' && pick.day === day && pick.a === pick.b && m !== pick.a) return setPick({ ...pick, b: m });
    setPick({ kind: 'new', day, a: m, b: m });
  };
  const write = async (f: () => Promise<string | null>) => {
    setBusy(true);
    const e = await f();
    setBusy(false);
    setError(e ?? '');
    if (!e) setPick(null);
  };
  const picked = (day: string, m: number) => pick?.kind === 'new' && pick.day === day && range && m >= range.start && m < range.end;
  return (
    <section className="block weekly-grid" data-node={node.id} aria-label={title} aria-busy={g.loading || busy || undefined}>
      <h2>{title}</h2>
      <div className="wg-scroll">
        <table>
          <thead>
            <tr>
              <td />
              {g.days.map((d) => (
                <th key={d.value} scope="col">
                  {d.label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {g.times.map((m) => (
              <tr key={m}>
                <th scope="row">{m % 60 === 0 ? hhmm(m) : <span className="wg-minor">{hhmm(m)}</span>}</th>
                {g.days.map((d) => {
                  const w = covering(g.byDay[d.value], m, g.step);
                  const sel = picked(d.value, m) || (pick?.kind === 'window' && w && pick.w.id === w.id);
                  const text = `${d.label} ${hhmm(m)}–${hhmm(m + g.step)}`;
                  const state = w ? `${hhmm(w.start)}–${hhmm(w.end)}` : ctx.s('weekly.free', 'free');
                  const interactive = w ? g.canRemoveWindow(w) : g.canAdd;
                  return (
                    <td key={d.value} className={w ? 'wg-set' : undefined} data-day={d.value} data-minute={m} data-window={w?.id}>
                      {interactive ? (
                        <button type="button" aria-label={`${text}: ${state}`} aria-pressed={!!sel} onClick={() => click(d.value, m)} />
                      ) : (
                        <span className="wg-cell" aria-label={`${text}: ${state}`} role="img" />
                      )}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {pick && (
        <div className="wg-bar" role="group" aria-label={ctx.s('weekly.selection', 'Selection')}>
          {pick.kind === 'new' && range ? (
            <>
              <span>
                {dayLabel(pick.day)} {hhmm(range.start)}–{hhmm(range.end)}
              </span>
              {clash && <span role="status">{ctx.s('weekly.overlap', 'This overlaps a time already set.')}</span>}
              <button type="button" className="btn primary" disabled={clash || busy} onClick={() => write(() => g.add(pick.day, range.start, range.end))}>
                {ctx.s('weekly.add', 'Add')}
              </button>
            </>
          ) : pick.kind === 'window' ? (
            <>
              <span>
                {dayLabel(pick.w.day)} {hhmm(pick.w.start)}–{hhmm(pick.w.end)}
              </span>
              <button type="button" className="btn danger" disabled={busy} onClick={() => write(() => g.remove(pick.w))}>
                {ctx.s('weekly.remove', 'Remove')}
              </button>
            </>
          ) : null}
          <button type="button" className="btn" onClick={() => (setPick(null), setError(''))}>
            {ctx.s('weekly.clear', 'Clear selection')}
          </button>
        </div>
      )}
      {error && <p role="alert">{error}</p>}
    </section>
  );
}
