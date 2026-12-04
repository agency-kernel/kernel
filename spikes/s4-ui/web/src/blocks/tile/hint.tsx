// A tile's hint (G20): a tooltip shown while the pointer is over the tile or the tile holds keyboard focus, and the
// tile's accessible description. A tile with a hint and no link takes focus itself, so a keyboard reaches the hint;
// a tile with a link describes the link. Hidden by CSS until hover or focus (`.tile-hint`), never removed, so the
// description stays in the accessibility tree. WCAG 2.2 SC 1.4.13: the tooltip touches the tile, so the pointer can
// move onto it without losing it (hoverable), and Escape hides it without moving focus (dismissible) until the
// pointer leaves the tile or focus leaves it; it stays while hovered or focused (persistent).
import { useEffect, useId, useRef, useState, type FocusEvent, type ReactNode, type RefObject } from 'react';

export type TileHintState = { id?: string; text?: string; ref: RefObject<HTMLElement | null>; dismissed: boolean; reset: () => void };

/** The hint's state for one tile: its tooltip id and text (none without a hint), and whether Escape dismissed it. */
export function useTileHint(hint: unknown): TileHintState {
  const raw = useId();
  const ref = useRef<HTMLElement | null>(null);
  const [dismissed, setDismissed] = useState(false);
  const has = typeof hint === 'string' && hint !== '';
  useEffect(() => {
    if (!has) return;
    // Escape reaches the document wherever focus is (also with the pointer alone over the tile).
    const onKey = (e: KeyboardEvent) => {
      const el = ref.current;
      if (e.key !== 'Escape' || !el) return;
      if (el.matches(':hover') || el.contains(document.activeElement)) setDismissed(true);
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [has]);
  const reset = () => setDismissed(false);
  return has ? { id: `tile-hint-${raw.replace(/[^a-zA-Z0-9_-]/g, '')}`, text: hint as string, ref, dismissed, reset } : { ref, dismissed: false, reset };
}

/** The tooltip element; nothing without a hint. */
export function TileHint({ id, text }: { id?: string; text?: string }): ReactNode {
  if (!id || !text) return null;
  return (
    <span role="tooltip" id={id} className="tile-hint">
      {text}
    </span>
  );
}

/** Props for the tile's own element: the ref and dismissal handlers, and, without a link, focus and description. */
export function hintSection(h: TileHintState, linked: boolean): Record<string, unknown> {
  if (!h.id) return {};
  return {
    ref: h.ref,
    'data-hint-dismissed': h.dismissed ? '' : undefined,
    onMouseLeave: h.reset,
    onBlur: (e: FocusEvent<HTMLElement>) => {
      if (!e.currentTarget.contains(e.relatedTarget as Node | null)) h.reset();
    },
    ...(linked ? {} : { tabIndex: 0, 'aria-describedby': h.id }),
  };
}

/** Props for the tile's link: it carries the description. */
export function hintLink(h: TileHintState): { 'aria-describedby'?: string } {
  return h.id ? { 'aria-describedby': h.id } : {};
}
