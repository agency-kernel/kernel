// The session assistant (f-ai-assistant, part 2), shown beside the call by the dock (`live.tsx`) to the people the join
// answer offers it (the session's tutors, as the agency lists them). Four suggested questions and a box: each question
// goes with the conversation so far, the answer is shown, and the page keeps the conversation (the server keeps
// nothing) for the whole call: hidden while the line is down, shown again with it once joined again. Leaving the call
// ends it. A refusal (switched off, not connected, the month's limit) says so, and the question stays in the box.
import { useEffect, useRef, useState } from 'react';
import { useHoldPopups } from '@s4/runtime/host';
import type { CallAnswer } from './board-view.tsx';

/** One message of the conversation, as the route takes it: the person's or the assistant's. */
export type AssistantSaid = { from: 'person' | 'assistant'; text: string };
/** The session assistant's route for this call's session (the block's `assistant` call, with its arguments). */
export type AssistantApi = (messages: AssistantSaid[]) => Promise<CallAnswer>;

/** The suggested questions, in the order shown: their strings are the agency's to word. */
export const SUGGESTIONS = ['exercises', 'key_points', 'revisit', 'tips'] as const;

/** The assistant's text and whether it was cut short, or null: not an answer (a blank text included). */
export function answerOf(body: unknown): { text: string; cut: boolean } | null {
  const b = body as { text?: unknown; cut_short?: unknown } | null;
  return b && typeof b.text === 'string' && b.text.trim() ? { text: b.text, cut: b.cut_short === true } : null;
}

/** ADR 036: whether the panel holds popups back: while it is shown and holds a question being typed or asked (an ask
 *  that fails puts it back in the box). A hidden panel holds none: it keeps its text for when it is shown again, and a
 *  person on "the call was cut off" must still get theirs. */
export const holdsPopups = ({ text, busy, hidden }: { text: string; busy: boolean; hidden: boolean }): boolean => !hidden && (!!text.trim() || busy);

export function CallAssistant({ api, s, hidden }: { api: AssistantApi; s: (key: string, fallback?: string) => string; hidden?: boolean }) {
  const [said, setSaid] = useState<AssistantSaid[]>([]);
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const [cut, setCut] = useState(false);
  useHoldPopups(holdsPopups({ text, busy, hidden: !!hidden }));
  const box = useRef<HTMLTextAreaElement>(null);
  const asked = useRef(false);
  // the buttons are disabled while the assistant answers: focus goes back to the box once it answered or refused
  useEffect(() => {
    if (busy) asked.current = true;
    else if (asked.current) box.current?.focus();
  }, [busy]);
  const send = async (question: string) => {
    const q = question.trim();
    if (!q || busy) return;
    const now: AssistantSaid[] = [...said, { from: 'person', text: q }];
    setSaid(now);
    setText('');
    setBusy(true);
    setFailed(null);
    setCut(false);
    const a: CallAnswer = await api(now).catch(() => ({ ok: false, status: 0, errors: [] }));
    setBusy(false);
    const got = a.ok ? answerOf(a.body) : null;
    if (!got) {
      const code = a.ok ? undefined : a.errors[0]?.code;
      const key = `video.assistant.${code}`;
      const known = code ? s(key, '') : '';
      setFailed(known && known !== key ? known : s('video.assistant.error', 'The assistant could not answer. Try again later.'));
      // the conversation goes back to before the question, which stays in the box to be asked again
      setSaid(said);
      setText(q);
      return;
    }
    setSaid([...now, { from: 'assistant', text: got.text }]);
    setCut(got.cut);
  };
  return (
    <section className="vc-assistant" aria-labelledby="vc-assistant-title" data-call-assistant hidden={hidden}>
      <h3 id="vc-assistant-title">{s('video.assistant.title', 'Session assistant')}</h3>
      <p className="muted">{s('video.assistant.note', 'Do not write a pupil\'s name: the assistant is told only some of the session\'s facts (such as its kind and times), never who the pupils are.')}</p>
      <div className="vc-assistant-suggestions" role="group" aria-label={s('video.assistant.suggested', 'Suggested questions')}>
        {SUGGESTIONS.map((k) => (
          <button key={k} type="button" className="btn" disabled={busy} data-suggestion={k} onClick={() => void send(s(`video.assistant.ask.${k}`, k))}>
            {s(`video.assistant.ask.${k}`, k)}
          </button>
        ))}
      </div>
      {said.length > 0 && (
        <ol className="vc-assistant-log" aria-live="polite">
          {said.map((m, i) => (
            <li key={i} data-from={m.from}>
              <span className="vc-assistant-who">{s(`video.assistant.${m.from}`, m.from === 'person' ? 'You:' : 'Assistant:')}</span> {m.text}
            </li>
          ))}
        </ol>
      )}
      {/* always there, so a screen reader announces the wait when it starts */}
      <p className="muted" role="status">{busy ? s('video.assistant.waiting', 'The assistant is answering…') : ''}</p>
      {cut && <p className="muted">{s('video.assistant.cut', 'The answer was cut short. Ask for the rest if you need it.')}</p>}
      {failed && <p role="alert">{failed}</p>}
      <form
        className="vc-assistant-ask"
        onSubmit={(e) => {
          e.preventDefault();
          void send(text);
        }}
      >
        <label htmlFor="vc-assistant-q">{s('video.assistant.label', 'Your question')}</label>
        <textarea ref={box} id="vc-assistant-q" rows={2} value={text} readOnly={busy} onChange={(e) => setText(e.target.value)} />
        <button type="submit" className="btn primary" disabled={busy || !text.trim()}>
          {s('video.assistant.send', 'Ask')}
        </button>
      </form>
    </section>
  );
}
