// `order@1` on the web: the list's rows in their order, each with a handle when the reader may reorder. Drag a handle
// onto another row to move the row there; or focus a handle and press ArrowUp / ArrowDown (Home / End: first, last)
// to move the row one place. The new position is announced; a refusal shows. Without the edit command, or for a row
// the reader may not edit, no handles: a plain ordered list. The highlighted row (the one just created) is marked.
import { useLayoutEffect, useRef, useState } from 'react';
import type { NodeProps } from '@s4/runtime/host';
import { useOrder } from './hooks.ts';
import './styles.css';

export function OrderBlock({ node, ctx }: NodeProps) {
  const o = useOrder(node, ctx);
  const [error, setError] = useState('');
  const [said, setSaid] = useState('');
  const [busy, setBusy] = useState(false);
  const [over, setOver] = useState<number | null>(null);
  const dragged = useRef<number | null>(null);
  const handles = useRef<Record<string, HTMLButtonElement | null>>({});
  // A handle loses the focus while its move is saved: the row moved takes it back when that ends, unless the person has
  // gone on to something else. Only then: an order read later never moves the focus.
  const moved = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (moved.current && document.activeElement === document.body) handles.current[moved.current]?.focus();
  }, [busy]);
  if (!o.ok) return null;
  const title: string = node.props.title ?? ctx.s('order.title', 'Order');
  const n = o.items.length;
  const position = (label: string, k: number) => ctx.s('order.position', '{label}: position {pos} of {count}').replace('{label}', label).replace('{pos}', String(k + 1)).replace('{count}', String(n));
  const run = async (from: number, to: number) => {
    if (busy) return;
    const t = Math.max(0, Math.min(n - 1, to));
    if (t === from) return;
    const item = o.items[from];
    setBusy(true);
    setError('');
    setSaid(position(item.label, t));
    moved.current = item.id;
    const e = await o.moveTo(from, t);
    setBusy(false);
    setError(e ?? '');
  };
  const key = (e: React.KeyboardEvent, k: number) => {
    const to = e.key === 'ArrowUp' ? k - 1 : e.key === 'ArrowDown' ? k + 1 : e.key === 'Home' ? 0 : e.key === 'End' ? n - 1 : null;
    if (to === null) return;
    e.preventDefault();
    run(k, to);
  };
  return (
    <section className="block order" data-node={node.id} aria-label={title} aria-busy={o.loading || busy || undefined}>
      <h2>{title}</h2>
      {o.canMove && <p className="order-hint">{ctx.s('order.hint', 'Drag a row by its handle, or focus the handle and use the arrow keys.')}</p>}
      <ol>
        {o.items.map((it, k) => {
          const isNew = !!o.highlight && it.id === o.highlight;
          return (
            <li
              key={it.id}
              data-id={it.id}
              className={[isNew ? 'order-new' : '', over === k ? 'order-over' : ''].filter(Boolean).join(' ') || undefined}
              onDragOver={o.canMove ? (e) => (e.preventDefault(), setOver(k)) : undefined}
              onDragLeave={o.canMove ? () => setOver((v) => (v === k ? null : v)) : undefined}
              onDrop={
                o.canMove
                  ? (e) => {
                      e.preventDefault();
                      setOver(null);
                      const from = dragged.current;
                      dragged.current = null;
                      if (from !== null) run(from, k);
                    }
                  : undefined
              }
            >
              {o.canMove && (
                <button
                  type="button"
                  className="order-handle"
                  draggable
                  ref={(el) => {
                    handles.current[it.id] = el;
                  }}
                  aria-label={`${ctx.s('order.reorder', 'Reorder')} ${position(it.label, k)}`}
                  aria-roledescription={ctx.s('order.handle', 'reorder handle')}
                  disabled={busy}
                  onKeyDown={(e) => key(e, k)}
                  onDragStart={(e) => {
                    dragged.current = k;
                    e.dataTransfer.setData('text/plain', it.id);
                  }}
                  onDragEnd={() => ((dragged.current = null), setOver(null))}
                >
                  <span aria-hidden="true">⠿</span>
                </button>
              )}
              <span className="order-label">{it.label}</span>
              {isNew && <span className="order-badge">{ctx.s('order.new', 'New')}</span>}
            </li>
          );
        })}
      </ol>
      <p className="order-live" role="status" aria-live="polite">
        {said}
      </p>
      {error && <p role="alert">{error}</p>}
    </section>
  );
}
