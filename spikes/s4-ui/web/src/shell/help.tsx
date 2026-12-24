// The shell's help panel (bo-help-content item 3): a footer item of kind `help` opens it. It shows what `GET /v1/help`
// answers for the signed-in person: the help text of their own audiences (the server picks them from their roles),
// the agency's phone number and its help page. Nothing is set: the panel says so. Hiding grants nothing: the kernel
// decides who reads help.
import { createContext, useContext, useEffect, useRef, useState } from 'react';
import type { Help } from '@s4/runtime';
import { useModal } from '../blocks/overlay/web';
import './help.css';

/** Opens the help panel; null where the shell draws none (the item then follows its link). */
export const HelpOpener = createContext<(() => void) | null>(null);
export const useHelpOpener = () => useContext(HelpOpener);

type HelpApi = { help?: () => Promise<Help | { error: unknown }> };

type Props = { api: HelpApi; strings: Record<string, string>; onClose: () => void };

export function HelpPanel({ shown, ...p }: Props & { shown: boolean }) {
  return shown ? <HelpDialog {...p} /> : null;
}

/** Mounted only while open: the drawer's `useModal` holds Tab inside, closes on Escape wherever focus is in it, and
 * gives focus back to the item that opened it. */
function HelpDialog({ api, strings, onClose }: Props) {
  const s = (k: string) => strings[k] ?? k;
  const [got, setGot] = useState<Help | 'loading' | 'error'>('loading');
  const ref = useRef<HTMLDivElement>(null);
  useModal(ref, onClose);
  useEffect(() => {
    let on = true;
    (api.help ? api.help() : Promise.resolve({ error: 'none' }))
      .then((h) => on && setGot('error' in h ? 'error' : h))
      .catch(() => on && setGot('error'));
    return () => {
      on = false;
    };
  }, [api]);
  const texts = typeof got === 'object' ? Object.values(got.texts).filter((t) => t.trim()) : [];
  const empty = typeof got === 'object' && !got.link && !got.phone && texts.length === 0;
  return (
    <div className="help-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div ref={ref} className="help-dialog" role="dialog" aria-modal="true" aria-labelledby="shell-help-title" tabIndex={-1}>
        <div className="help-head">
          <h2 id="shell-help-title">{s('shell.help.title')}</h2>
          <button type="button" className="btn help-close" aria-label={s('shell.help.close')} onClick={onClose}>
            <span aria-hidden="true">×</span>
          </button>
        </div>
        {got === 'loading' && <p className="muted">{s('shell.help.loading')}</p>}
        {got === 'error' && <p role="alert">{s('shell.help.error')}</p>}
        {empty && <p>{s('shell.help.none')}</p>}
        {texts.map((t, i) => (
          <p key={i} className="help-text">
            {t}
          </p>
        ))}
        {typeof got === 'object' && (got.phone || got.link) && (
          <ul className="help-contact">
            {got.phone && (
              <li>
                {s('shell.help.phone')} <a href={`tel:${got.phone.replace(/[^+0-9]/g, '')}`}>{got.phone}</a>
              </li>
            )}
            {got.link && (
              <li>
                <a href={got.link} target="_blank" rel="noopener noreferrer">
                  {s('shell.help.page')}
                </a>
              </li>
            )}
          </ul>
        )}
      </div>
    </div>
  );
}
