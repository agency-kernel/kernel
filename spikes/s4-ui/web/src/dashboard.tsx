// k-dashboard-personal on the web: a personal grid shows the person's layout. Customise opens it for arranging: each
// tile gets Move earlier and Move later (keyboard and tap), a size and, when it may be hidden, Hide; a hidden tile is
// listed under the grid with Show. With a mouse a tile can also be dragged onto another's place. Save keeps the layout
// with the person, Cancel drops it, Back to the standard removes it. A live region says where a moved tile now is.
import { useEffect, useRef, type DragEvent, type ReactNode } from 'react';
import { TILE_SIZES, type TileSize } from '@s4/schema';
import { tileSpan } from '@s4/runtime';
import { useHoldPopups, type NodeProps } from '@s4/runtime/host';
import { tileName, usePersonalGrid } from './dashboard-hook.ts';
import './dashboard.css';

const SIZE_TEXT: Record<TileSize, [string, string]> = {
  small: ['dashboard.size_small', 'Small'],
  medium: ['dashboard.size_medium', 'Medium'],
  large: ['dashboard.size_large', 'Large'],
};

export function PersonalGrid({ node, ctx, gap }: NodeProps & { gap: React.CSSProperties }) {
  const g = usePersonalGrid(node, ctx);
  // ADR 036: no popup over an arrangement not saved yet, nor over a save on its way
  useHoldPopups(g.changed || g.saving);
  const s = ctx.s;
  const root = useRef<HTMLDivElement>(null);
  // the control pressed keeps the focus where its tile went (a move re-orders the cells): the first of the places
  // named that holds a control the person can press, so the focus is never left on the page itself
  const focusAfter = useRef<string[] | null>(null);
  const focusOn = (...sel: string[]) => (focusAfter.current = sel);
  useEffect(() => {
    const sels = focusAfter.current;
    if (!sels) return;
    for (const sel of sels) {
      const el = [...(root.current?.querySelectorAll<HTMLElement>(sel) ?? [])].find((e) => !(e as HTMLButtonElement).disabled);
      if (el) {
        focusAfter.current = null;
        return el.focus();
      }
    }
  });
  const inTile = (id: string) => [`[data-tile="${id}"] [data-shift]`, `[data-tile="${id}"] select`];
  const visible = g.tiles.filter((t) => t.shown);
  const hidden = g.tiles.filter((t) => !t.shown);
  const drag = useRef<string | null>(null);
  const onDrop = (onto: string) => (e: DragEvent) => {
    e.preventDefault();
    if (drag.current) g.drop(drag.current, onto);
    drag.current = null;
  };
  const cells: ReactNode[] = visible.map((t, i) => {
    const c = g.byId.get(t.id)!;
    const name = tileName(c);
    const span = tileSpan(t, c.span ?? 12, g.personal);
    return (
      <div
        key={t.id}
        className={g.editing ? 'cell dash-tile editing' : 'cell dash-tile'}
        data-tile={t.id}
        style={{ gridColumn: `span ${span}` }}
        draggable={g.editing || undefined}
        onDragStart={g.editing ? (e) => ((drag.current = t.id), e.dataTransfer.setData('text/plain', t.id)) : undefined}
        onDragOver={g.editing ? (e) => e.preventDefault() : undefined}
        onDrop={g.editing ? onDrop(t.id) : undefined}
      >
        {g.editing ? (
          <div className="dash-controls" role="group" aria-label={name}>
            <button type="button" className="btn" data-shift="earlier" disabled={i === 0 || g.saving} onClick={() => (focusOn(`[data-tile="${t.id}"] [data-shift="earlier"]`, ...inTile(t.id)), g.step(t.id, -1))}>
              {s('dashboard.earlier', 'Earlier')}
            </button>
            <button type="button" className="btn" data-shift="later" disabled={i === visible.length - 1 || g.saving} onClick={() => (focusOn(`[data-tile="${t.id}"] [data-shift="later"]`, ...inTile(t.id)), g.step(t.id, 1))}>
              {s('dashboard.later', 'Later')}
            </button>
            <label className="dash-size">
              <span>{s('dashboard.size', 'Size')}</span>
              <select value={t.size ?? ''} disabled={g.saving} onChange={(e) => g.resize(t.id, (e.target.value || null) as TileSize | null)}>
                <option value="">{s('dashboard.size_own', 'As the page sets it')}</option>
                {TILE_SIZES.map((z) => (
                  <option key={z} value={z}>
                    {s(...SIZE_TEXT[z])}
                  </option>
                ))}
              </select>
            </label>
            {g.hideable(t.id) && (
              <button type="button" className="btn" data-hide disabled={g.saving} onClick={() => (focusOn(`[data-show="${t.id}"]`, '[data-shift]', '[data-stop]'), g.show(t.id, false))}>
                {s('dashboard.hide', 'Hide')}
              </button>
            )}
          </div>
        ) : null}
        {ctx.render(c)}
      </div>
    );
  });
  return (
    <div className="dash" ref={root} data-dashboard={node.id}>
      {g.canKeep && (
        <div className="dash-bar">
          {g.editing ? (
            <>
              <button type="button" className="btn primary" data-save disabled={!g.changed || g.saving} onClick={() => (focusOn('[data-customise]', '[data-stop]'), g.save())}>
                {s('dashboard.save', 'Save')}
              </button>
              <button type="button" className="btn" data-stop disabled={g.saving} onClick={() => (focusOn('[data-customise]'), g.abandon())}>
                {s('dashboard.stop', 'Stop')}
              </button>
              <button type="button" className="btn" data-reset disabled={g.saving} onClick={() => (focusOn('[data-customise]', '[data-stop]'), g.reset())}>
                {s('dashboard.reset', 'Back to the standard')}
              </button>
            </>
          ) : (
            <button type="button" className="btn" data-customise aria-expanded={false} onClick={() => (focusOn('[data-shift]', '.dash-controls select', '[data-show]', '[data-stop]'), g.begin())}>
              {s('dashboard.customise', 'Customise')}
            </button>
          )}
          {g.failed && (
            <span role="alert" className="dash-failed">
              {s('dashboard.not_kept', 'Your layout was not kept. Try again.')}
            </span>
          )}
        </div>
      )}
      <div className="grid" style={gap}>
        {cells}
      </div>
      {g.editing && hidden.length > 0 && (
        <section className="dash-hidden" aria-label={s('dashboard.hidden', 'Hidden tiles')}>
          <h3>{s('dashboard.hidden', 'Hidden tiles')}</h3>
          <ul>
            {hidden.map((t) => (
              <li key={t.id} data-hidden={t.id}>
                <span>{tileName(g.byId.get(t.id))}</span>
                <button type="button" className="btn" data-show={t.id} disabled={g.saving} aria-label={s('dashboard.show_one', 'Show {name}').replace('{name}', tileName(g.byId.get(t.id)))} onClick={() => (focusOn(...inTile(t.id)), g.show(t.id, true))}>
                  {s('dashboard.show', 'Show')}
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      <span className="visually-hidden" role="status" aria-live="polite">
        {g.editing ? g.said : ''}
      </span>
    </div>
  );
}
