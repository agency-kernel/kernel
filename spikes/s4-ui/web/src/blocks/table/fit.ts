// G-RESP-2: a records table hides its lowest-priority columns while it is wider than its frame, and shows them again
// when the frame grows. Measured, not guessed: after each layout the table's width is compared with the frame's.
import { useLayoutEffect, useState } from 'react';
import './styles.css';

/**
 * How many columns of `order` (hide order, from `hideOrder`) to hide so that the table inside the frame fits, and the
 * ref callback that names the frame. Starts from none whenever the frame's width or `key` (rows, columns) changes,
 * then hides one more per layout pass while the table still overflows. Each pass runs before paint, so the reader
 * never sees the wide table.
 */
export function useColumnFit(order: readonly number[], key: unknown): [number, (el: HTMLElement | null) => void] {
  const [frame, setFrame] = useState<HTMLElement | null>(null);
  const [hidden, setHidden] = useState(0);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    if (!frame || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => setWidth(Math.round(frame.clientWidth)));
    ro.observe(frame);
    return () => ro.disconnect();
  }, [frame]);
  // a new width or new content: measure again from all columns shown
  useLayoutEffect(() => setHidden(0), [width, key, order.length]);
  useLayoutEffect(() => {
    const table = frame?.querySelector('table');
    if (!frame || !table || hidden >= order.length) return;
    if (table.scrollWidth > frame.clientWidth + 1) setHidden(hidden + 1);
  });
  return [Math.min(hidden, order.length), setFrame];
}
