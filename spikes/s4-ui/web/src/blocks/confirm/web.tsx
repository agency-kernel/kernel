// The in-app confirmation (G-UX-2): an action declared with `confirm` asks in a themed modal dialog, never the
// browser's own box. The question is the action's confirm text; the dismiss button has the focus (a slip of Enter
// does nothing), Escape cancels, and the confirm button carries the action's label, red when `danger`.
import { useEffect, useId, useRef } from 'react';
import type { RenderCtx } from '@s4/runtime/host';
import './styles.css';

export type ConfirmAsk = { text: string; label: string; danger?: boolean };

export function ConfirmDialog({ ask, ctx, onYes, onNo }: { ask: ConfirmAsk; ctx: RenderCtx; onYes: () => void; onNo: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => {
    const d = ref.current;
    // G-RESP-4: what had focus when the question opened (the action's button) gets it back when it closes
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (d && !d.open) d.showModal?.();
    return () => {
      d?.close?.();
      if (opener?.isConnected) opener.focus({ preventScroll: true });
    };
  }, []);
  return (
    <dialog
      ref={ref}
      className="confirm-dialog"
      role="alertdialog"
      aria-modal="true"
      aria-labelledby={`${id}-q`}
      onCancel={(e) => (e.preventDefault(), onNo())}
    >
      <p id={`${id}-q`}>{ask.text}</p>
      <div className="confirm-actions">
        <button type="button" className="btn" autoFocus data-confirm="no" onClick={onNo}>
          {ctx.s('form.dismiss', 'Back')}
        </button>
        <button type="button" className={`btn ${ask.danger ? 'danger' : 'primary'}`} data-confirm="yes" onClick={onYes}>
          {ask.label}
        </button>
      </div>
    </dialog>
  );
}
