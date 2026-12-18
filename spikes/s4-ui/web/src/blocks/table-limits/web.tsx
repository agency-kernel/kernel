// The row's overflow menu on the web (block B2): a "More actions" button (aria-haspopup, aria-expanded) opening a
// menu of the remaining actions; arrows move, Escape or a choice closes and returns focus to the button. Each item
// is the table's own action element, so a refused or unavailable action looks and behaves as it does inline.
import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { menuMove } from './overflow.ts';
import './styles.css';

export function RowActionsMenu({ label, items }: { label: string; items: ReactNode[] }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const btn = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const focusables = () => [...(menu.current?.querySelectorAll<HTMLElement>('button:not([disabled]), a[href]') ?? [])];
  useEffect(() => {
    if (open) focusables()[0]?.focus();
  }, [open]);
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => !menu.current?.contains(e.target as Node) && e.target !== btn.current && setOpen(false);
    document.addEventListener('mousedown', away);
    return () => document.removeEventListener('mousedown', away);
  }, [open]);
  if (!items.length) return null;
  const close = () => (setOpen(false), btn.current?.focus());
  return (
    <span className="row-more">
      <button ref={btn} type="button" className="btn" aria-haspopup="menu" aria-expanded={open} aria-controls={id} onClick={() => setOpen(!open)}>
        {label}
      </button>
      {open && (
        <div
          id={id}
          ref={menu}
          role="menu"
          aria-label={label}
          className="row-more-menu"
          onKeyDown={(e) => {
            // keys inside an action's own dialog or input are that action's (a confirmation's Tab, Escape)
            if ((e.target as HTMLElement).closest('dialog, .row-input')) return;
            if (e.key === 'Escape' || e.key === 'Tab') return close();
            const els = focusables();
            const j = menuMove(els.indexOf(document.activeElement as HTMLElement), e.key, els.length);
            if (j === null) return;
            e.preventDefault();
            els[j].focus();
          }}
          onClick={(e) => {
            if (!(e.target as HTMLElement).closest('button:not([aria-haspopup]), a[href]')) return;
            // an action that asks first (a confirmation, an input) keeps the menu, and so itself, open until it is answered
            requestAnimationFrame(() => menu.current?.querySelector('dialog, .row-input') || setOpen(false));
          }}
        >
          {items.map((it, i) => (
            <div role="none" key={i}>
              {it}
            </div>
          ))}
        </div>
      )}
    </span>
  );
}
