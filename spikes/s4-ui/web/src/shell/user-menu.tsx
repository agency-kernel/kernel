// G-PCM2-MENU: at the compact size the header's own controls (light/dark, search, sign out) fold into one user menu
// button instead of a row of buttons under the page title. A menu button (aria-haspopup, aria-expanded) opens a
// role=menu list: the scheme as a menuitemcheckbox, search and sign out as menuitems. Arrow keys move, Escape closes
// and gives focus back to the button; choosing an item closes the menu, gives focus back to the button, then runs the item
// (so a dialog the item opens, such as search, returns focus to the button when it closes: the item is gone by then).
import { useEffect, useId, useRef, useState, type KeyboardEvent } from 'react';
import { Icon } from '../icons.tsx';
import type { DocUserMenu } from '@s4/schema';
import type { BadgeApi } from './nav-badge.ts';
import { initials, useUserName } from './user-name.ts';

export type MenuItem = { id: string; label: string; icon: string; checked?: boolean; radio?: boolean; lang?: string; run: () => void };

/** G-PCC-PW10: with `nameFrom`, the button shows the person's initials and name (the name hidden at the compact size).
 *  G-PCC #380: with `role`, the reader's role in plain words follows the name, and is part of the button's name (a
 *  screen reader hears "Ada Lovelace, Coordinator, Account"); without a name, the button is named by the role. At the
 *  compact size (`compact`), where the bar keeps the initials alone, and whenever no name is drawn (the button is an
 *  icon), the open menu starts with the role, as a disabled item the arrow keys pass over. */
export function UserMenu({ label, items, nameFrom, role, compact = false, api, tick }: { label: string; items: MenuItem[]; nameFrom?: DocUserMenu['name_from']; role?: string; compact?: boolean; api?: BadgeApi; tick?: unknown }) {
  const name = useUserName(api, nameFrom, tick);
  const [open, setOpen] = useState(false);
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const entries = () => Array.from(list.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]:not([aria-disabled="true"])') ?? []);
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
      <button
        ref={button}
        type="button"
        className={name ? 'btn user-menu-open user-menu-named' : 'btn icon-btn user-menu-open'}
        aria-label={[name, role, label].filter(Boolean).join(', ')}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={() => setOpen(!open)}
      >
        {name ? (
          <>
            <span className="user-menu-initials" aria-hidden="true">
              {initials(name)}
            </span>
            <span className="user-menu-name" aria-hidden="true" title={name}>
              {name}
              {role && <span className="user-menu-role">{`, ${role}`}</span>}
            </span>
          </>
        ) : (
          <Icon name="user" />
        )}
      </button>
      {open && (
        <ul ref={list} id={id} role="menu" aria-label={label} className="user-menu-list">
          {(compact || !name) && role && (
            <li role="none">
              <button type="button" role="menuitem" aria-disabled="true" tabIndex={-1} className="user-menu-role">
                <span>{name ? `${name}, ${role}` : role}</span>
              </button>
            </li>
          )}
          {items.map((it) => (
            <li key={it.id} role="none">
              <button
                type="button"
                role={it.checked === undefined ? 'menuitem' : it.radio ? 'menuitemradio' : 'menuitemcheckbox'}
                aria-checked={it.checked}
                lang={it.lang}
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
