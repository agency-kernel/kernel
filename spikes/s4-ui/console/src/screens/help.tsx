import { useEffect, useMemo, useState } from 'react';
import { loadOverlays, OVERLAYS, saveDraft, type Got } from './api';
import { screenStrings, type ST } from './i18n';
import { changeCount, setLabel, type Doc, type HelpDecl, type Overlays } from './model';
import { SupportDetails } from './support';
import './screens.css';

/**
 * The tenant's Help page (bo-help-content, ADR 030 decision 12): the help text each audience reads in the apps' Help,
 * per language, as the agency words it (empty: the standard text). The apps show each person their own audience's
 * text only; the link and the phone number are settings (Settings, Help). Every change is saved to the draft; Changes
 * & publish makes it live.
 */
export function HelpPage({ token, tenant, locale }: { token: string; tenant: string; locale: string }) {
  const t = useMemo(() => screenStrings(locale), [locale]);
  const [o, setO] = useState<Got<Overlays>>({ state: 'loading' });
  useEffect(() => {
    let on = true;
    setO({ state: 'loading' });
    loadOverlays(token, tenant).then((x) => on && setO(x));
    return () => {
      on = false;
    };
  }, [token, tenant]);
  if (o.state === 'loading') return <p className="muted">{t('screens.loading')}</p>;
  if (o.state === 'error') return <p className="card error">{t('screens.error', { message: o.message })}</p>;
  // A server without help answers no `help`: the page waits rather than offer texts nobody reads.
  if (o.state === 'not-connected' || !o.data.help)
    return (
      <div className="card note" data-state="not-connected">
        <p>{t('screens.not_connected')}</p>
        <SupportDetails names={[`GET ${OVERLAYS} (help)`, 'GET /v1/help']} />
      </div>
    );
  return <HelpTexts o={o.data} setO={(d) => setO({ state: 'ok', data: d })} token={token} tenant={tenant} locale={locale} t={t} />;
}

function HelpTexts({ o, setO, token, tenant, locale, t }: { o: Overlays; setO: (o: Overlays) => void; token: string; tenant: string; locale: string; t: ST }) {
  const [lang, setLang] = useState(o.languages.includes(locale) ? locale : o.languages[0]);
  const [error, setError] = useState('');
  const save = async (draft: Doc) => {
    const r = await saveDraft(token, tenant, o, draft);
    if (r.state === 'ok') {
      setError('');
      setO(r.data);
    } else if (r.state === 'error') setError(r.message);
  };
  const n = changeCount(o.draft, o.live);
  const help = o.help ?? [];
  return (
    <div className="screens help">
      <header className="screens-head">
        <p className="muted">{t('help.lead')}</p>
        <a className={`btn ${n ? 'primary' : 'quiet'}`} href={`#/tenant/${encodeURIComponent(tenant)}/publish`} data-testid="draft-count">
          {n === 0 ? t('screens.no_draft') : n === 1 ? t('screens.draft_count_one') : t('screens.draft_count', { n })}
        </a>
      </header>
      <p className="card note" data-testid="help-contact">
        {t('help.contact')} <a href={`#/tenant/${encodeURIComponent(tenant)}/settings`}>{t('help.contact_link')}</a>
      </p>
      <div className="pills" role="group" aria-label={t('screens.language')}>
        {o.languages.map((l) => (
          <button key={l} type="button" className="chip" aria-pressed={l === lang} onClick={() => setLang(l)}>
            {l.toUpperCase()}
          </button>
        ))}
      </div>
      {help.length === 0 && <p className="muted">{t('help.none')}</p>}
      {help.map((d) => (
        <AudienceText key={`${d.audience}.${lang}.${o.version}`} d={d} own={o.draft.labels[lang]?.[d.key]} lang={lang} t={t} set={(x) => save(setLabel(o.draft, lang, d.key, x))} />
      ))}
      {error && (
        <p className="error" role="alert">
          {t('screens.error', { message: error })}
        </p>
      )}
    </div>
  );
}

function AudienceText({ d, own, lang, t, set }: { d: HelpDecl; own: string | undefined; lang: string; t: ST; set: (text: string | undefined) => void }) {
  const pack = d.pack[lang] ?? '';
  const name = d.names[lang] ?? d.names.en ?? '';
  const [text, setText] = useState(own ?? '');
  // empty or the standard text itself: back to the standard text (no override kept)
  const commit = () => {
    const x = text.trim();
    const next = x === '' || x === pack ? undefined : x;
    if (next !== own) set(next);
  };
  return (
    <section className="card term" data-audience={d.audience}>
      <h2>{name}</h2>
      <label>
        {t('help.text', { audience: name })}
        <textarea className={text ? 'own' : ''} rows={3} value={text} placeholder={pack} onChange={(e) => setText(e.target.value)} onBlur={commit} />
      </label>
      <button type="button" className="btn quiet" disabled={own === undefined} onClick={() => set(undefined)}>
        {t('help.reset')}
      </button>
      <figure className="help-preview">
        <figcaption>{t('help.preview', { audience: name })}</figcaption>
        <p>{text.trim() || pack}</p>
      </figure>
      <SupportDetails names={[d.key]} />
    </section>
  );
}
