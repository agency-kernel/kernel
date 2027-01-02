// The row's overflow menu on the web (block B2): a "More actions" button (aria-haspopup, aria-expanded) opening a
// menu of the remaining actions; arrows move, Escape or a choice closes and returns focus to the button. Each item
// is the table's own action element, so a refused or unavailable action looks and behaves as it does inline.
import { Icon } from '../../icons.tsx';
import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { menuMove } from './overflow.ts';
import './styles.css';

export function RowActionsMenu({ label, items, one }: { label: string; items: ReactNode[]; /** All of a row's actions (`list.actions: menu`): a small dots button, its list over the frame. */ one?: boolean }) {
  const [open, setOpen] = useState(false);
  const [, moved] = useState(0);
  const id = useId();
  const btn = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const focusables = () => [...(menu.current?.querySelectorAll<HTMLElement>('button:not([disabled]), a[href]') ?? [])];
  useEffect(() => {
    if (open) focusables()[0]?.focus();
  }, [open]);
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => !menu.current?.contains(e.target as Node) && !btn.current?.contains(e.target as Node) && setOpen(false);
    // a list over the frame goes with its button when something scrolls
    const scrolled = () => one && moved((n) => n + 1);
    document.addEventListener('mousedown', away);
    document.addEventListener('scroll', scrolled, true);
    return () => (document.removeEventListener('mousedown', away), document.removeEventListener('scroll', scrolled, true));
  }, [open]);
  if (!items.length) return null;
  // over the frame: on the side of the button with more room, and no higher than that room; the rest scrolls
  const at = () => {
    const b = btn.current!.getBoundingClientRect();
    const side = { right: Math.max(0, document.documentElement.clientWidth - b.right) };
    return b.top > innerHeight - b.bottom ? { ...side, bottom: innerHeight - b.top, maxHeight: b.top } : { ...side, top: b.bottom, maxHeight: innerHeight - b.bottom };
  };
  const close = () => (setOpen(false), btn.current?.focus());
  return (
    <span className="row-more" data-one={one || undefined}>
      <button ref={btn} type="button" className="btn" aria-haspopup="menu" aria-expanded={open} aria-controls={id} aria-label={one ? label : undefined} onClick={() => setOpen(!open)}>
        {one ? <Icon name="more-horizontal" /> : label}
      </button>
      {open && (
        <div
          id={id}
          ref={menu}
          role="menu"
          aria-label={label}
          className="row-more-menu"
          data-one={one || undefined}
          style={one ? at() : undefined}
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
            // an action that asks first (a confirmation, an input) keeps the menu, and so itself, open until it is
            // answered; so does a link asked for at the click, whose refusal shows beside it
            requestAnimationFrame(() => menu.current?.querySelector('dialog, .row-input, [data-link-from][aria-busy]') || setOpen(false));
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
