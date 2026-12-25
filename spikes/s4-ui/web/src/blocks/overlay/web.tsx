// G-RESP-4: a modal overlay keeps the keyboard inside it, closes on Escape, and gives focus back to what opened it.
// The drawer draws a scrim over the page (token color.overlay.scrim) and keeps its close link in a sticky header.
import { useLayoutEffect, useRef, type ReactNode, type RefObject } from 'react';
import { FOCUSABLE, wrapTab } from './logic.ts';
import './styles.css';

/**
 * Makes `ref` modal while mounted: focus moves into it (unless something inside already took it), Tab and Shift+Tab
 * wrap at its edges, Escape calls `onEscape` (not when a dialog opened inside it has the key), and on unmount focus
 * goes back to the element that had it when the overlay opened, if that is still on the page.
 */
export function useModal(ref: RefObject<HTMLElement | null>, onEscape: () => void) {
  const escape = useRef(onEscape);
  escape.current = onEscape;
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const opener = document.activeElement instanceof HTMLElement && !el.contains(document.activeElement) ? document.activeElement : null;
    if (!el.contains(document.activeElement)) el.focus({ preventScroll: true });
    const onKey = (e: KeyboardEvent) => {
      // a dialog shown inside the overlay (a confirmation) answers its own keys
      if (e.defaultPrevented || (e.target instanceof Element && e.target.closest('dialog')?.open)) return;
      // an open list in a field closes on its own Escape first; the next one closes the overlay
      if (e.key === 'Escape' && e.target instanceof Element && e.target.closest('[data-escape="own"]')) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        escape.current();
        return;
      }
      if (e.key !== 'Tab') return;
      const items = [...el.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((x) => x.getClientRects().length > 0);
      const to = wrapTab(items.indexOf(document.activeElement as HTMLElement), items.length, e.shiftKey);
      if (to === null) return;
      e.preventDefault();
      (to === -1 ? el : items[to]).focus();
    };
    el.addEventListener('keydown', onKey);
    return () => {
      el.removeEventListener('keydown', onKey);
      if (opener?.isConnected) opener.focus({ preventScroll: true });
    };
  }, []);
}

/** The drawer region: a scrim over the page and a modal side panel with a sticky header holding its close link. */
export function ModalDrawer({ label, dismiss, body }: { label: string; dismiss: { href: string; label: string }; body: ReactNode }) {
  const ref = useRef<HTMLElement>(null);
  const leave = () => void (location.hash = dismiss.href);
  useModal(ref, leave);
  return (
    <>
      <div className="overlay-scrim" data-scrim aria-hidden="true" onClick={leave} />
      <aside ref={ref} role="dialog" aria-modal="true" aria-label={label} className="drawer" tabIndex={-1}>
        <div className="drawer-head">
          <a className="btn drawer-close" href={dismiss.href}>
            {dismiss.label}
          </a>
        </div>
        {body}
      </aside>
    </>
  );
}
