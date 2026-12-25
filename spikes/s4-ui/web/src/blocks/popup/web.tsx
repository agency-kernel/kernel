// Popups on the web (ADR 036): one dialog, sheet or full screen over the app, and banners above the page. The dialog
// is modal through the shared overlay (G-RESP-4); a blocking one closes by its own buttons only, and signing out
// always stays possible.
import { useId, useRef } from 'react';
import { usePopups, type RenderCtx } from '@s4/runtime/host';
import type { Popup, PopupAction, PopupState } from '@s4/runtime';
import { useModal } from '../overlay/web.tsx';
import { popupButtons, popupError } from './logic.ts';
import './styles.css';

type Act = (p: Popup, what: PopupAction | 'snooze') => void;
type Props = { p: Popup; error: PopupState['error']; strings: Record<string, string>; act: Act };

/** Every other open dialog: a drawer, a confirmation, an import, the search. */
const OTHERS = 'dialog[open], [aria-modal="true"]:not([data-popup])';
/** Resolves once no other dialog is open. */
export function overlaysGone(): Promise<void> {
  if (!document.querySelector(OTHERS)) return Promise.resolve();
  return new Promise((done) => {
    const o = new MutationObserver(() => {
      if (document.querySelector(OTHERS)) return;
      o.disconnect();
      done();
    });
    o.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['open', 'aria-modal'] });
  });
}

function Buttons({ p, strings, act }: Omit<Props, 'error'>) {
  return popupButtons(p, strings).map((b) => (
    <button key={b.key} type="button" className={b.primary ? 'btn primary' : 'btn'} data-popup-action={b.key} onClick={() => act(p, b.what)}>
      {b.label}
    </button>
  ));
}

function PopupDialog({ p, error, strings, act, signOut }: Props & { signOut?: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const id = useId();
  const close = () => !p.blocking && act(p, { close: true });
  useModal(ref, close);
  const wrong = popupError(p, error, strings);
  return (
    <>
      {/* a press beside the popup must not take the focus: from the body, Tab would walk the page behind */}
      <div className="overlay-scrim popup-scrim" aria-hidden="true" onMouseDown={(e) => e.preventDefault()} onClick={close} />
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-labelledby={`${id}-t`}
        aria-describedby={p.text ? `${id}-d` : undefined}
        className={`popup popup-${p.as}`}
        data-popup={p.id}
        data-blocking={p.blocking || undefined}
        tabIndex={-1}
      >
        <h2 id={`${id}-t`}>{p.title}</h2>
        {p.text && (
          <p id={`${id}-d`} className="popup-text">
            {p.text}
          </p>
        )}
        {wrong && (
          <p role="alert" className="form-error">
            {wrong}
          </p>
        )}
        <div className="popup-actions">
          {p.blocking && signOut && (
            <button type="button" className="btn popup-sign-out" onClick={signOut}>
              {strings['shell.sign_out'] ?? 'shell.sign_out'}
            </button>
          )}
          <Buttons p={p} strings={strings} act={act} />
        </div>
      </div>
    </>
  );
}

/** The app's popups. The banner region is always there, so a banner added later is announced (politely). */
export function Popups({ ctx, signOut }: { ctx: RenderCtx; signOut?: () => void }) {
  const { popup, banners, error, act } = usePopups(ctx, 'web', overlaysGone);
  const strings = ctx.doc.strings;
  if (!ctx.doc.nav.popups) return null;
  return (
    <>
      <div className="popup-banners" aria-live="polite">
        {banners.map((b) => (
          <div key={b.id} className="popup-banner" data-popup-banner={b.id}>
            <div className="popup-banner-text">
              <strong>{b.title}</strong>
              {b.text && <span>{b.text}</span>}
              {popupError(b, error, strings) && <span role="alert">{popupError(b, error, strings)}</span>}
            </div>
            <Buttons p={b} strings={strings} act={act} />
          </div>
        ))}
      </div>
      {popup && <PopupDialog key={`${popup.id}:${popup.revision}`} p={popup} error={error} strings={strings} act={act} signOut={signOut} />}
    </>
  );
}
