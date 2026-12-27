// A popup as a person will see it: drawn in a frame of a phone's or a computer's screen, with the app's own stylesheet,
// the overlay's stylesheet (the darkened page behind), the popup block's own stylesheet and its button rules
// (web/src/blocks/overlay and popup: imported), in the platform's colours.
// The dialog and banner markup is a copy of web/src/blocks/popup/web.tsx (its component needs the app's live popup
// state), placed as the app places it, in `.app > .body`. Keep the two in step. The frame is its own viewport, so a
// sheet sits at its bottom and a screen fills it, as in the app. A frame wider than the card is scaled down, never cut.
// A placeholder such as {first_name} is shown as typed: the app fills it in for each person. Nothing is sent: a press
// on a button does nothing.
import { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { Popup as Drawn } from '@s4/runtime';
import { popupButtons } from '../../../web/src/blocks/popup/logic.ts';
import webCss from '../../../web/src/styles.css?inline';
import overlayCss from '../../../web/src/blocks/overlay/styles.css?inline';
import popupCss from '../../../web/src/blocks/popup/styles.css?inline';
import appEn from '../../../fixtures/core/i18n.en.yaml?raw';
import appFr from '../../../fixtures/core/i18n.fr.yaml?raw';
import type { Key, T } from '../i18n';
import { compile } from '../theme-model';
import type { Popup } from './popups';

/** The app's own words for the buttons it adds (close, later, sign out), in the popup's language. */
const APP: Record<string, string> = { en: appEn, fr: appFr };
export function appWords(lang: string): Record<string, string> {
  const src = APP[lang] ?? APP.en;
  const out: Record<string, string> = {};
  for (const k of ['shell.popup.close', 'shell.popup.snooze', 'shell.sign_out']) {
    const m = src.match(new RegExp(`^${k.replace(/\./g, '\\.')}:\\s*(.*)$`, 'm'));
    if (m) out[k] = m[1].trim().replace(/^(['"])(.*)\1$/, '$2');
  }
  return out;
}

/** A text in `lang`, else in English, else in any language: the server's own choice (popups_tenant `text_in`). */
export function textIn(texts: Record<string, Record<string, string>> | undefined, key: string | undefined, lang: string): string {
  if (!key || !texts) return '';
  return texts[lang]?.[key] ?? texts.en?.[key] ?? Object.values(texts).find((l) => l[key] !== undefined)?.[key] ?? '';
}

/** The draft's popup as the app draws it, in `lang`; an empty text reads as none, as the app is sent none. */
export function drawn(p: Popup, texts: Record<string, Record<string, string>> | undefined, lang: string): Drawn {
  const say = (k?: string) => textIn(texts, k, lang);
  return {
    id: p.id,
    revision: 0,
    as: p.as,
    blocking: p.blocking === true,
    title: say(p.title),
    text: say(p.text).trim() ? say(p.text) : null,
    // a button whose words are still missing reads "…", never as the app's "Close" (the page says the words are missing)
    actions: (p.actions ?? []).map((a) => ({ ...a, label: a.label ? say(a.label) || '…' : undefined })),
    snooze: p.snooze != null,
  };
}

/** The screens shown: a phone and a computer, each by its width and height in CSS pixels. */
const SCREENS = { phone: [390, 740], computer: [1024, 640] } as const;
type Width = keyof typeof SCREENS;

export function PopupPreview({ p, texts, langs, first, t }: { p: Popup; texts: Record<string, Record<string, string>> | undefined; langs: string[]; first: string; t: T }) {
  const [width, setWidth] = useState<Width>('phone');
  const [lang, setLang] = useState(langs.includes(first) ? first : langs[0]);
  const frame = useRef<HTMLIFrameElement>(null);
  const [body, setBody] = useState<HTMLElement | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState(0);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setRoom(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const vars = useMemo(
    () => Object.fromEntries(Object.entries(compile({}, {}, 'light').css).map(([k, v]) => [`--${k.replace(/\./g, '-')}`, v])),
    [],
  );
  useEffect(() => {
    const doc = frame.current?.contentDocument;
    if (!doc) return;
    doc.open();
    doc.write('<!doctype html><html><head><meta charset="utf-8"></head><body></body></html>');
    doc.close();
    const style = doc.createElement('style');
    style.textContent = [webCss, overlayCss, popupCss].join('\n');
    doc.head.appendChild(style);
    for (const [k, v] of Object.entries(vars)) doc.documentElement.style.setProperty(k, v);
    setBody(doc.body);
  }, [vars]);
  const x = drawn(p, texts, lang);
  const words = appWords(lang);
  const [w, h] = SCREENS[width];
  // the whole screen and its 1px border, smaller when the card is narrower than it
  const scale = room > 0 ? Math.min(1, room / (w + 2)) : 1;
  const buttons = popupButtons(x, words).map((b) => (
    <button key={b.key} type="button" className={b.primary ? 'btn primary' : 'btn'} data-popup-action={b.key}>
      {b.label}
    </button>
  ));
  const page = (
    <div className="app" data-state="ready">
      <div className="body">
      {x.as === 'banner' ? (
        <div className="popup-banners">
          <div className="popup-banner" data-popup-banner={x.id}>
            <div className="popup-banner-text">
              <strong>{x.title}</strong>
              {x.text && <span>{x.text}</span>}
            </div>
            {buttons}
          </div>
        </div>
      ) : (
        <>
          <div className="overlay-scrim popup-scrim" aria-hidden="true" />
          <div role="dialog" aria-label={x.title} className={`popup popup-${x.as}`} data-popup={x.id}>
            <h2>{x.title}</h2>
            {x.text && <p className="popup-text">{x.text}</p>}
            <div className="popup-actions">
              {x.blocking && <button type="button" className="btn popup-sign-out">{words['shell.sign_out']}</button>}
              {buttons}
            </div>
          </div>
        </>
      )}
      </div>
    </div>
  );
  return (
    <fieldset data-preview>
      <legend>{t('popups.preview')}</legend>
      <div role="group" aria-label={t('popups.preview.width')} className="pills">
        {(Object.keys(SCREENS) as Width[]).map((k) => (
          <button key={k} type="button" aria-pressed={k === width} onClick={() => setWidth(k)}>
            {t(`popups.preview.${k}` as Key)}
          </button>
        ))}
      </div>
      <div role="group" aria-label={t('popups.preview.lang')} className="pills">
        {langs.map((l) => (
          <button key={l} type="button" aria-pressed={l === lang} onClick={() => setLang(l)}>
            {t(`popups.lang.${l}` as Key)}
          </button>
        ))}
      </div>
      <p className="muted">{t('popups.preview.note')}</p>
      <div ref={box} className="popup-preview-box" style={{ height: (h + 2) * scale }}>
        <iframe ref={frame} className="popup-preview-frame" title={t('popups.preview')} data-testid="popup-preview" style={{ width: w, height: h, transform: `scale(${scale})` }} />
      </div>
      {body && createPortal(page, body)}
    </fieldset>
  );
}
