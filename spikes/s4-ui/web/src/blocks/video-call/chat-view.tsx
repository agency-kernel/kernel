// The call's chat (row k-call-chat-files, part 1), shown beside the call by the dock (`live.tsx`), so a page change
// keeps it with the call. It reads the chat when the call is joined, each time the call tells of a new message (the
// server's notice on the `chat` topic, row k-call-chat-trace part 2), now and then in case a notice was missed
// (`chat.ts`), and after each send. A "not found" means no chat for this person (the agency
// turned it off, or they are not in the call): nothing is shown. Only the server's answer is ever shown as the chat:
// a message written here is posted, and its answer (or a refusal) is shown. A person who may not write (staff who
// watch) reads it and gets no box to write in.
import { useCallback, useEffect, useRef, useState } from 'react';
import { useHoldPopups } from '@s4/runtime/host';
import type { CallAnswer, Person } from './board-view.tsx';
import { authorOf, CHAT_SAFETY_READ_MS, chatOf, messageOf, refusalOf, withSent, type Chat } from './chat.ts';

/** The chat's routes for this call's session (the block's `chat` calls, with their arguments). */
export type ChatApi = {
  read(): Promise<CallAnswer>;
  send(body: string): Promise<CallAnswer>;
};

export function CallChat({
  api,
  s,
  people,
  me,
  onNotice,
}: {
  api: ChatApi;
  s: (key: string, fallback?: string) => string;
  people: Person[];
  /** This person's id in the call (the author id of their own messages), once joined. */
  me: string | null;
  /** Follows the call's notices of a new message; returns the unfollow. */
  onNotice?: (fn: () => void) => () => void;
}) {
  const [chat, setChat] = useState<Chat | null>(null);
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const list = useRef<HTMLOListElement>(null);
  // Each read and each send's answer takes the next number (`asked`); `shown` is the number of the last answer shown.
  // An answer older than the one shown is dropped, so a late read never takes back a message a send just showed. Any
  // answer newer than it is shown, however long it took: a slow line still shows its reads (review rev7 #212).
  const asked = useRef(0);
  const shown = useRef(0);
  const read = useCallback(() => {
    const n = ++asked.current;
    void api.read().then(
      (r) => {
        if (n < shown.current) return;
        shown.current = n;
        // not found: no chat for this person (switched off, not in the call, the call over)
        if (!r.ok && r.status === 404) return setChat(null);
        const c = r.ok ? chatOf(r.body) : null;
        if (c) setChat(c);
      },
      () => undefined,
    );
  }, [api]);
  useEffect(() => {
    read();
    const timer = setInterval(read, CHAT_SAFETY_READ_MS);
    const unfollow = onNotice?.(read);
    return () => {
      clearInterval(timer);
      unfollow?.();
    };
  }, [read, onNotice]);
  // the newest message in view when one comes
  const count = chat?.messages.length ?? 0;
  useEffect(() => {
    const el = list.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [count]);
  useHoldPopups(!!chat && !!text.trim()); // ADR 036: no popup over unsaved input
  if (!chat) return null;
  const send = () => {
    if (busy) return;
    const sending = text;
    setBusy(true);
    setRefused(null);
    void api
      .send(sending)
      .then(
        (r) => {
          if (r.ok) {
            const m = messageOf(r.body);
            shown.current = ++asked.current;
            if (m) setChat((c) => (c ? withSent(c, m) : c));
            // the box keeps what was typed while the message was on its way (review rev7 #212)
            setText((t) => (t === sending ? '' : t));
            return;
          }
          // not found: the chat is no longer this person's (the call is over, the agency turned it off)
          if (r.status === 404) return ((shown.current = ++asked.current), setChat(null));
          const why = refusalOf(r.errors);
          setRefused(s(why.key, why.text).replace('{max}', why.max ?? String(chat.maxChars)));
        },
        () => setRefused(s('video.chat.failed', 'The message could not be sent.')),
      )
      .finally(() => setBusy(false));
  };
  return (
    <section className="vc-chat" aria-label={s('video.chat.title', 'Chat')} data-call-chat={chat.mayWrite ? 'write' : 'read'}>
      <h3>{s('video.chat.title', 'Chat')}</h3>
      {chat.messages.length === 0 && <p className="vc-chat-empty">{s('video.chat.none', 'No message yet.')}</p>}
      <ol ref={list} aria-live="polite">
        {chat.messages.map((m) => {
          const a = authorOf(m.by, me, people);
          return (
            <li key={m.id} data-chat-message={m.id} data-chat-mine={a.key === 'video.chat.you' ? '' : undefined}>
              <span className="vc-chat-by">{a.key ? s(a.key, a.text) : a.text}</span>
              <span className="vc-chat-body">{m.body}</span>
            </li>
          );
        })}
      </ol>
      {chat.mayWrite && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            send();
          }}
        >
          <input
            type="text"
            value={text}
            maxLength={chat.maxChars}
            aria-label={s('video.chat.write', 'Write a message')}
            placeholder={s('video.chat.write', 'Write a message')}
            onChange={(e) => setText(e.target.value)}
            data-chat-input
          />
          <button className="btn" type="submit" disabled={busy} data-chat-send>
            {s('video.chat.send', 'Send')}
          </button>
        </form>
      )}
      {refused && (
        <p role="alert" data-chat-refused>
          {refused}
        </p>
      )}
    </section>
  );
}
