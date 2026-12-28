// The shell's toast stack on the web: command results and refusals as a short stack of toasts. A success or info
// toast closes itself after TOAST_MS (paused while pointed at or focused); a refusal stays until closed. Polite
// announcement for a result, assertive for a refusal; tones are tone-registry tokens only (toasts.css).
import { useCallback, useEffect, useRef, useState } from 'react';
import { dismissToast, pushToast, toastAssertive, toastLifetime, toastOfResult, type Toast } from './toasts.ts';
import './toasts.css';

/** Strings the stack reads from the document (`shell.toast.*`, `toast.done`); a missing one reads as its key, as `ctx.s` does. */
type Strings = Record<string, string | undefined>;

// onExpire: the timer ran out (never moves focus); onClose: the person closed it with its button.
function ToastItem({ t, closeLabel, onExpire, onClose }: { t: Toast; closeLabel: string; onExpire: (id: number) => void; onClose: (id: number) => void }) {
  const [paused, setPaused] = useState(false);
  const ms = toastLifetime(t.tone);
  useEffect(() => {
    if (ms === null || paused) return;
    const h = setTimeout(() => onExpire(t.id), ms);
    return () => clearTimeout(h);
  }, [t.id, ms, paused, onExpire]);
  return (
    <div
      className="toast"
      data-toast={t.id}
      data-tone={t.tone}
      role={toastAssertive(t.tone) ? 'alert' : 'status'}
      onMouseEnter={() => setPaused(true)}
      onMouseLeave={() => setPaused(false)}
      onFocus={() => setPaused(true)}
      onBlur={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && setPaused(false)}
    >
      <span className="toast-text">{t.text}</span>
      <button type="button" className="toast-close" aria-label={closeLabel} onClick={() => onClose(t.id)}>
        <span aria-hidden="true">×</span>
      </button>
    </div>
  );
}

/** The stack, fed by the host's command results: `resultId` changes once per result (the same text twice is two
 * results), `message` is that result's text. The live container is always mounted, so a toast added later is announced. */
export function Toasts({ message, resultId, strings }: { message: string | null; resultId: number; strings: Strings }) {
  const [list, setList] = useState<Toast[]>([]);
  const next = useRef(1);
  // a stack drawn anew (the page's loading state came between) shows a toast still current: the host keeps one across
  // a page only when it must outlive it (k-offline-queue: kept writes sent as their form goes to its next page)
  const seen = useRef(message === null ? resultId : -1);
  const box = useRef<HTMLDivElement>(null);
  // where focus was before it entered the stack: it goes back there when the last focused toast closes
  const before = useRef<HTMLElement | null>(null);
  const pendingFocus = useRef<number | null>(null);
  useEffect(() => {
    // a ref, not the effect alone: StrictMode runs this effect twice for one result
    if (resultId === seen.current) return;
    seen.current = resultId;
    if (message === null) return;
    const t = { id: next.current++, ...toastOfResult(message, strings['toast.done']) };
    setList((l) => pushToast(l, t));
  }, [resultId, message]);
  // a timer close only removes its toast: focus and every other toast's pause stay as they are. Stable, and it reads
  // the current list in the updater, so a timer started on an older render never works on a stale list.
  const expire = useCallback((id: number) => setList((l) => dismissToast(l, id)), []);
  // a close the person started on a toast that holds focus: focus goes to the next toast's close button (or the
  // previous one), else back where it came from, never to the page body
  const close = useCallback((id: number) => {
    const own = box.current?.querySelector(`[data-toast="${id}"]`);
    const focused = !!own && own.contains(document.activeElement);
    setList((l) => {
      if (focused) {
        const i = l.findIndex((x) => x.id === id);
        const rest = l.filter((x) => x.id !== id);
        pendingFocus.current = rest.length ? rest[Math.min(i, rest.length - 1)].id : -1;
      }
      return dismissToast(l, id);
    });
  }, []);
  useEffect(() => {
    const want = pendingFocus.current;
    if (want === null) return;
    pendingFocus.current = null;
    const btn = box.current?.querySelector<HTMLButtonElement>(`[data-toast="${want}"] .toast-close`);
    if (btn) btn.focus();
    else if (before.current?.isConnected) before.current.focus();
  }, [list]);
  return (
    <div
      ref={box}
      className="toasts"
      aria-live="polite"
      onFocus={(e) => {
        const from = e.relatedTarget as HTMLElement | null;
        if (!box.current?.contains(from)) before.current = from;
      }}
    >
      {list.map((t) => (
        <ToastItem key={t.id} t={t} closeLabel={strings['shell.toast.close'] ?? 'shell.toast.close'} onExpire={expire} onClose={close} />
      ))}
    </div>
  );
}
