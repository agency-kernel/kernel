// The shell's search on the web (Mod+K, or the header's Search button): a modal dialog that searches the pruned
// navigation items and each record source the document carries (only those this principal may read and open). Keyboard
// only usable: arrows move through the hits, Enter opens one, Esc closes, Tab stays in the dialog, and focus goes back
// to where it was when the dialog opened.
import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { DocNavItem, DocSearchSource } from '@s4/schema';
import type { EntityMeta } from '@s4/runtime';
import { toHash } from '@s4/runtime/host';
import { isMac, isSearchKey, moveActive, navHits, rowHits, type Hit } from './search.ts';
import { Icon } from '../icons.tsx';
import './search.css';

type Strings = Record<string, string | undefined>;
type QueryApi = { query(id: string, args: Record<string, string>): unknown; queries?: Record<string, { entity: string }>; meta?(entity: string): Promise<EntityMeta | null> };
type Meta = EntityMeta | null;
type Rows = Record<string, unknown>[];

/** `trigger: false` draws no button of its own (G-PCM2-MENU: the user menu opens it through `opener`); Mod+K still works.
 * `icon` (G-PCC-PW10): the button is an icon, its name the label, its tooltip the label and the shortcut.
 * `say`: how a detail beside a name reads, with the metadata of the source's entity (a role by its label). */
export function Search({ items, sources, api, say, strings, trigger = true, icon = false, opener: external }: { items: DocNavItem[]; sources: DocSearchSource[]; api: QueryApi; say?: (meta: Meta, field: string, value: unknown) => string; strings: Strings; trigger?: boolean; icon?: boolean; opener?: { current: (() => void) | null } }) {
  const s = (k: string) => strings[k] ?? k;
  const [open, setOpen] = useState(false);
  const [text, setText] = useState('');
  const [active, setActive] = useState(-1);
  const [rows, setRows] = useState<Record<string, Rows | null>>({});
  const metas = useRef<Record<string, Meta>>({});
  const opener = useRef<HTMLElement | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const dialog = useRef<HTMLDivElement>(null);
  const mac = isMac(typeof navigator === 'undefined' ? '' : navigator.platform);

  const show = () => {
    opener.current = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : button.current;
    setText('');
    setActive(-1);
    setOpen(true);
  };
  if (external) external.current = show;
  const close = () => {
    setOpen(false);
    const back = opener.current?.isConnected ? opener.current : button.current;
    // after the dialog is gone, so focus is not pulled back into it
    queueMicrotask(() => back?.focus());
  };

  // Mod+K anywhere opens it (or closes it again)
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      if (!isSearchKey(e, mac)) return;
      e.preventDefault();
      if (open) close();
      else show();
    };
    window.addEventListener('keydown', on);
    return () => window.removeEventListener('keydown', on);
  });

  useEffect(() => {
    if (open) input.current?.focus();
  }, [open]);

  // each source is asked once per text (the records API searches on the server with `q`; the hits are matched here
  // again, so an API that ignores `q` gives the same hits)
  useEffect(() => {
    if (!open || sources.length === 0) return;
    let on = true;
    setRows(Object.fromEntries(sources.map((x) => [x.id, null])));
    const h = setTimeout(() => {
      const ask = (src: DocSearchSource, args: Record<string, string>) => Promise.resolve(api.query(src.query, args)) as Promise<any>;
      // a source with details waits for its entity's metadata, asked beside the rows, so a code is never shown before
      // its label; a refused one (null) leaves the details out
      const worded = async (src: DocSearchSource) => {
        const entity = api.queries?.[src.query]?.entity;
        if (src.details && entity && api.meta) metas.current[src.id] = await api.meta(entity).catch(() => null);
      };
      for (const src of sources) {
        const wording = worded(src);
        ask(src, text.trim() ? { q: text.trim() } : {})
          // an entity with no searchable field refuses `q`: its first page, matched here, instead
          .then((r) => (r?.error && text.trim() ? ask(src, {}) : r))
          .then((r) => wording.then(() => r))
          .then((r) => {
            if (on) setRows((cur) => ({ ...cur, [src.id]: r && !r.error && Array.isArray(r.rows) ? r.rows : [] }));
          });
      }
    }, 150);
    return () => {
      on = false;
      clearTimeout(h);
    };
  }, [open, text, sources]);

  const groups: { id: string; label: string; hits: Hit[] }[] = [
    { id: 'pages', label: s('shell.search.pages'), hits: navHits(items, text) },
    ...sources.map((x) => ({ id: x.id, label: x.label, hits: rows[x.id] ? rowHits(rows[x.id]!, metas.current[x.id] === null ? { ...x, details: undefined } : x, text, say && ((f, v) => say(metas.current[x.id] ?? null, f, v))) : [] })),
  ].filter((g) => g.hits.length > 0);
  const flat = groups.flatMap((g) => g.hits);
  const busy = open && sources.some((x) => !rows[x.id]);
  const pick = Math.min(active, flat.length - 1);

  const go = (h: Hit) => {
    close();
    location.hash = toHash(h.route, h.args);
  };
  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      close();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      setActive(moveActive(pick, e.key === 'ArrowDown' ? 1 : -1, flat.length));
    } else if (e.key === 'Enter' && e.target === input.current) {
      e.preventDefault();
      const h = flat[pick < 0 ? 0 : pick];
      if (h) go(h);
    } else if (e.key === 'Tab') {
      // the focus trap: Tab and Shift+Tab go round the dialog's own controls
      const f = [...(dialog.current?.querySelectorAll<HTMLElement>('input, button') ?? [])];
      const i = f.indexOf(document.activeElement as HTMLElement);
      e.preventDefault();
      f[(i + (e.shiftKey ? -1 : 1) + f.length) % f.length]?.focus();
    }
  };

  const id = 'shell-search';
  const optId = (h: Hit) => `${id}-${h.key.replace(/[^a-zA-Z0-9_-]/g, '_')}`;
  return (
    <>
      {trigger && icon && (
        <button ref={button} type="button" className="btn icon-btn search-open" aria-label={s('shell.search.open')} title={`${s('shell.search.open')} (${mac ? '⌘K' : 'Ctrl K'})`} aria-haspopup="dialog" aria-keyshortcuts={mac ? 'Meta+K' : 'Control+K'} onClick={show}>
          <Icon name="search" />
        </button>
      )}
      {trigger && !icon && (
        <button ref={button} type="button" className="btn search-open" aria-haspopup="dialog" aria-keyshortcuts={mac ? 'Meta+K' : 'Control+K'} onClick={show}>
          <span aria-hidden="true">⌕</span> {s('shell.search.open')} <kbd aria-hidden="true">{mac ? '⌘K' : 'Ctrl K'}</kbd>
        </button>
      )}
      {/* over the whole page, wherever the shell stands its button: a sticky menu would rank it with the menu */}
      {open && createPortal(
        <div className="search-backdrop" onMouseDown={(e) => e.target === e.currentTarget && close()}>
          <div ref={dialog} className="search-dialog" role="dialog" aria-modal="true" aria-labelledby={`${id}-title`} onKeyDown={onKey}>
            <div className="search-head">
              <h2 id={`${id}-title`}>{s('shell.search.title')}</h2>
              <button type="button" className="btn search-close" aria-label={s('shell.search.close')} onClick={close}>
                <span aria-hidden="true">×</span>
              </button>
            </div>
            <input
              ref={input}
              type="search"
              className="search-input"
              role="combobox"
              aria-label={s('shell.search.input')}
              aria-expanded={flat.length > 0}
              aria-controls={`${id}-list`}
              aria-autocomplete="list"
              aria-activedescendant={pick >= 0 && flat[pick] ? optId(flat[pick]) : undefined}
              autoComplete="off"
              value={text}
              onChange={(e) => {
                setText(e.target.value);
                setActive(-1);
              }}
            />
            <div id={`${id}-list`} role="listbox" aria-label={s('shell.search.title')} className="search-list">
              {groups.map((g) => (
                <div key={g.id} role="group" aria-labelledby={`${id}-g-${g.id}`} data-group={g.id}>
                  <p id={`${id}-g-${g.id}`} className="search-group" role="presentation">
                    {g.label}
                  </p>
                  {g.hits.map((h) => {
                    const on = flat[pick] === h;
                    return (
                      <div key={h.key} id={optId(h)} role="option" aria-selected={on} className="search-hit" data-hit={h.key} onMouseDown={(e) => e.preventDefault()} onClick={() => go(h)}>
                        {h.label}
                        {h.details && <span className="search-hit-details"> {h.details.join(' · ')}</span>}
                      </div>
                    );
                  })}
                </div>
              ))}
            </div>
            <p className="search-status" role="status">
              {busy ? s('shell.search.busy') : flat.length === 0 ? s('shell.search.none') : ''}
            </p>
          </div>
        </div>,
        document.querySelector('.app') ?? document.body,
      )}
    </>
  );
}
