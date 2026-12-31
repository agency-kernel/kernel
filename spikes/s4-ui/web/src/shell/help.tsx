// The shell's help panel (bo-help-content item 3): a footer item of kind `help` opens it. It shows what `GET /v1/help`
// answers for the signed-in person: the help text of their own audiences (the server picks them from their roles),
// the agency's phone number and its help page. Nothing is set: the panel says so. Hiding grants nothing: the kernel
// decides who reads help. Where the agency offers it (`chat` in the answer, f-ai-help-chat), the panel also holds the
// help chat: the person asks how to do something and reads the assistant's answer. The conversation lives here only,
// is sent whole with each question and is gone when the panel closes; the panel asks people to write no names.
import { createContext, useContext, useEffect, useRef, useState } from 'react';
import type { Help } from '@s4/runtime';
import { HelpBody, type HelpApi } from './help-body.tsx';
import { useModal } from '../blocks/overlay/web';
import './help.css';

/** Opens the help panel; null where the shell draws none (the item then follows its link). */
export const HelpOpener = createContext<(() => void) | null>(null);
export const useHelpOpener = () => useContext(HelpOpener);


/** `mode`: the app's mode the person is in (`context.mode`); an agency may give one a number of its own. */
type Props = { api: HelpApi; mode?: string; strings: Record<string, string>; onClose: () => void };

export function HelpPanel({ shown, ...p }: Props & { shown: boolean }) {
  return shown ? <HelpDialog {...p} /> : null;
}

/** Mounted only while open: the drawer's `useModal` holds Tab inside, closes on Escape wherever focus is in it, and
 * gives focus back to the item that opened it. */
function HelpDialog({ api, mode, strings, onClose }: Props) {
  const s = (k: string) => strings[k] ?? k;
  const [got, setGot] = useState<Help | 'loading' | 'error'>('loading');
  const ref = useRef<HTMLDivElement>(null);
  useModal(ref, onClose);
  useEffect(() => {
    let on = true;
    (api.help ? api.help(mode) : Promise.resolve({ error: 'none' }))
      .then((h) => on && setGot('error' in h ? 'error' : h))
      .catch(() => on && setGot('error'));
    return () => {
      on = false;
    };
  }, [api, mode]);
  return (
    <div className="help-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div ref={ref} className="help-dialog" role="dialog" aria-modal="true" aria-labelledby="shell-help-title" tabIndex={-1}>
        <div className="help-head">
          <h2 id="shell-help-title">{s('shell.help.title')}</h2>
          <button type="button" className="btn help-close" aria-label={s('shell.help.close')} onClick={onClose}>
            <span aria-hidden="true">×</span>
          </button>
        </div>
        <HelpBody got={got} api={api} s={s} />
      </div>
    </div>
  );
}
