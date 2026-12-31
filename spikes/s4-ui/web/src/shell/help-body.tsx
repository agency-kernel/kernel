// What the shell's help panel shows (shell/help.tsx): the help texts, the agency's contacts and, where the agency offers
// it (f-ai-help-chat), the help chat. Apart from the panel so a test renders it without the panel's styles.
import { useEffect, useRef, useState } from 'react';
import type { Help, HelpAnswer, HelpSaid } from '@s4/runtime';

type Failed = { error: { code?: string } | unknown };
export type HelpApi = { help?: (mode?: string) => Promise<Help | { error: unknown }>; helpChat?: (m: HelpSaid[]) => Promise<HelpAnswer | Failed> };

/** What the panel shows for `got`: the texts, the contacts, and the chat where the agency offers it. */
export function HelpBody({ got, api, s }: { got: Help | 'loading' | 'error'; api: HelpApi; s: (k: string) => string }) {
  const texts = typeof got === 'object' ? Object.values(got.texts).filter((t) => t.trim()) : [];
  const empty = typeof got === 'object' && !got.link && !got.phone && texts.length === 0;
  return (
    <>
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
      {typeof got === 'object' && got.chat && api.helpChat && <HelpChat ask={api.helpChat} s={s} />}
    </>
  );
}

/** The help chat: the conversation so far, a note to leave names out, and the question box. One question at a time. */
function HelpChat({ ask, s }: { ask: NonNullable<HelpApi['helpChat']>; s: (k: string) => string }) {
  const [said, setSaid] = useState<HelpSaid[]>([]);
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const [cut, setCut] = useState(false);
  const box = useRef<HTMLTextAreaElement>(null);
  const asked = useRef(false);
  // the button is disabled while the assistant answers: focus goes back to the box, inside the panel, once it answered
  // or refused, so Escape still closes the panel
  useEffect(() => {
    if (busy) asked.current = true;
    else if (asked.current) box.current?.focus();
  }, [busy]);
  const send = async () => {
    const q = text.trim();
    if (!q || busy) return;
    const asked: HelpSaid[] = [...said, { from: 'person', text: q }];
    setSaid(asked);
    setText('');
    setBusy(true);
    setFailed(null);
    setCut(false);
    const a = await ask(asked).catch(() => ({ error: {} }));
    setBusy(false);
    if ('error' in a) {
      const code = (a.error as { code?: string } | null)?.code;
      const known = code ? s(`shell.help.chat.${code}`) : '';
      setFailed(code && known !== `shell.help.chat.${code}` ? known : s('shell.help.chat.error'));
      // the question is kept in the box to be asked again (the box was read-only meanwhile, so nothing typed is
      // lost); the conversation goes back to before it
      setSaid(said);
      setText(q);
      return;
    }
    setSaid([...asked, { from: 'assistant', text: a.text }]);
    setCut(a.cut_short);
  };
  return (
    <section className="help-chat" aria-labelledby="shell-help-chat-title">
      <h3 id="shell-help-chat-title">{s('shell.help.chat.title')}</h3>
      <p className="muted help-chat-note">{s('shell.help.chat.note')}</p>
      {said.length > 0 && (
        <ol className="help-chat-log" aria-live="polite">
          {said.map((m, i) => (
            <li key={i} className={`help-chat-said help-chat-${m.from}`}>
              <span className="help-chat-who">{s(`shell.help.chat.${m.from}`)}</span> {m.text}
            </li>
          ))}
        </ol>
      )}
      {busy && <p className="muted" role="status">{s('shell.help.chat.waiting')}</p>}
      {cut && <p className="muted">{s('shell.help.chat.cut')}</p>}
      {failed && <p role="alert">{failed}</p>}
      <form
        className="help-chat-ask"
        onSubmit={(e) => {
          e.preventDefault();
          void send();
        }}
      >
        <label htmlFor="shell-help-chat-q">{s('shell.help.chat.label')}</label>
        <textarea ref={box} id="shell-help-chat-q" rows={2} value={text} readOnly={busy} onChange={(e) => setText(e.target.value)} />
        <button type="submit" className="btn" disabled={busy || !text.trim()}>
          {s('shell.help.chat.send')}
        </button>
      </form>
    </section>
  );
}
