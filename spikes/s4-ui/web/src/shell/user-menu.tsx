// G-PCM2-MENU: at the compact size the header's own controls (light/dark, search, sign out) fold into one user menu
// button instead of a row of buttons under the page title. A menu button (aria-haspopup, aria-expanded) opens a
// role=menu list: the scheme as a menuitemcheckbox, search and sign out as menuitems. Arrow keys move, Escape closes
// and gives focus back to the button; choosing an item closes the menu, gives focus back to the button, then runs the item
// (so a dialog the item opens, such as search, returns focus to the button when it closes: the item is gone by then).
import { useEffect, useId, useRef, useState, type KeyboardEvent } from 'react';
import { Icon } from '../icons.tsx';

export type MenuItem = { id: string; label: string; icon: string; checked?: boolean; run: () => void };

export function UserMenu({ label, items }: { label: string; items: MenuItem[] }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const entries = () => Array.from(list.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? []);
  useEffect(() => {
    if (open) entries()[0]?.focus();
  }, [open]);
  const close = (refocus = true, then?: () => void) => {
    setOpen(false);
    if (refocus) queueMicrotask(() => button.current?.focus());
    if (then) queueMicrotask(then);
  };
  const onKey = (e: KeyboardEvent) => {
    const all = entries();
    const at = all.indexOf(document.activeElement as HTMLElement);
    if (e.key === 'Escape') return e.preventDefault(), close();
    if (e.key === 'ArrowDown') return e.preventDefault(), all[(at + 1) % all.length]?.focus();
    if (e.key === 'ArrowUp') return e.preventDefault(), all[(at - 1 + all.length) % all.length]?.focus();
    if (e.key === 'Home') return e.preventDefault(), all[0]?.focus();
    if (e.key === 'End') return e.preventDefault(), all[all.length - 1]?.focus();
    if (e.key === 'Tab') close(false);
  };
  return (
    <div className="user-menu" onKeyDown={open ? onKey : undefined}>
      <button ref={button} type="button" className="btn icon-btn user-menu-open" aria-label={label} aria-haspopup="menu" aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => setOpen(!open)}>
        <Icon name="user" />
      </button>
      {open && (
        <ul ref={list} id={id} role="menu" aria-label={label} className="user-menu-list">
          {items.map((it) => (
            <li key={it.id} role="none">
              <button
                type="button"
                role={it.checked === undefined ? 'menuitem' : 'menuitemcheckbox'}
                aria-checked={it.checked}
                tabIndex={-1}
                onClick={() => close(true, it.run)}
              >
                <Icon name={it.icon} />
                <span>{it.label}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
