import { useState } from 'react';
import type { Key, T } from '../i18n';

/** Names by their plain labels; null where the server gives none. */
type Named = Record<string, string | null>;

/**
 * The agency's own popups (ADR 036 decision 8): one `popups/1` document, as a draft and live, with its texts in it.
 * GET /v1/popups (crates/server/src/popups.rs). This page reads them; changing them is boui/bo-popup-builder.
 */
export type Action = { route?: string; acknowledge?: boolean; close?: boolean; label?: string };
export type Popup = {
  id: string;
  as: Shape;
  blocking?: boolean;
  on: unknown[];
  for: { audience?: string | string[] }[];
  show: Show;
  from?: string;
  until?: string;
  title: string;
  text?: string;
  actions?: Action[];
  [more: string]: unknown;
};
export type Doc = { format: 'popups/1'; popups?: Popup[]; texts?: Record<string, Record<string, string>>; off?: string[]; [more: string]: unknown };
export type Docs = { version: number; draft: Doc; live: Doc; pack: { id: string; title: string | null; locked: boolean }[] };
type Shape = 'dialog' | 'sheet' | 'banner' | 'screen';
type Show = 'once' | 'every_time' | 'daily' | 'until_done';

// the pack's languages; an agency may write in one only (the reader's, then English, then any)
const LANGS = ['en', 'fr'];

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
/** Who sees it is a list of roles and nothing more: a platform, units, people or a condition (`when`) the page does not
 *  edit yet. */
const byRolesOnly = (p: Popup) => !p.when && !p.units && !p.people && p.for.every((f) => Object.keys(f).every((k) => k === 'audience'));
const rolesOf = (p: Popup) => [...new Set(p.for.flatMap((f) => (Array.isArray(f.audience) ? f.audience : f.audience ? [f.audience] : [])))];

export function PopupsPage({ docs: d, roles, t, locale }: { docs: Docs; roles: { names: string[]; labels: Named }; t: T; locale: string; token?: string; tenant: string }) {
  const w = d.draft;
  const popups = w.popups ?? [];
  const [chosen, setOpen] = useState<string | null>(null);
  // the one chosen, while it is there; else the first (another agency, or a new answer)
  const p = popups.find((x) => x.id === chosen) ?? popups[0];
  const open = p?.id ?? null;
  const waiting = !same(d.draft, d.live);
  const text = (key: string | undefined, lang: string) => (key ? (w.texts?.[lang]?.[key] ?? '') : '');
  // a popup's name in the console's language first, else in English, else in French (the pack's languages)
  const name = (x: Popup) => [locale, ...LANGS].map((l) => text(x.title, l)).find((s) => s.trim()) ?? '';
  const ack = p?.actions?.find((a) => a.acknowledge);

  return (
    <div className="popups-page">
      <section className="card" data-section="popups">
        <h2>{t('popups.title')}</h2>
        <p>{t('popups.intro')}</p>
        {waiting && <p data-waiting>{t('popups.waiting')}</p>}
        <div role="group" aria-label={t('popups.list')} className="pills">
          {popups.map((x) => (
            <button key={x.id} type="button" aria-pressed={x.id === open} onClick={() => setOpen(x.id)}>
              {name(x) || t('popups.untitled')}
            </button>
          ))}
        </div>
        {!popups.length && <p className="muted">{t('popups.none')}</p>}
      </section>

      {p && (
        <section className="card" data-section="popup" data-popup={p.id}>
          {LANGS.map((l) => (
            <fieldset key={l} data-lang={l}>
              <legend>{t(`popups.lang.${l}` as Key)}</legend>
              <label className="field">
                {t('popups.heading')}
                <input value={text(p.title, l)} readOnly />
              </label>
              <label className="field">
                {t('popups.body')}
                <textarea value={text(p.text, l)} readOnly />
              </label>
              {ack && (
                <label className="field">
                  {t('popups.ack_text')}
                  <input value={text(ack.label, l)} readOnly />
                </label>
              )}
            </fieldset>
          ))}
          <fieldset>
            <legend>{t('popups.who')}</legend>
            {!byRolesOnly(p) && <p className="muted" data-narrower>{t('popups.narrower')}</p>}
            {roles.names.map((r) => (
              <label key={r} className="field inline">
                <input type="checkbox" checked={rolesOf(p).includes(r)} readOnly disabled />
                {roles.labels[r] ?? r}
              </label>
            ))}
          </fieldset>
        </section>
      )}

      <section className="card" data-section="save">
        <p className="muted" data-later>{t('popups.later')}</p>
      </section>
    </div>
  );
}
