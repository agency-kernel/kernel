import { useEffect, useMemo, useRef, useState } from 'react';
import { agencyHash } from '../routes';
import { loadOverlays, OVERLAYS, type Got } from './api';
import { useDraftSave } from './draft';
import { screenStrings, type ST } from './i18n';
import { changeCount, setLabel, type Doc, type Overlays, type PublicDecl } from './model';
import { SupportDetails } from './support';
import './screens.css';

type Key = Parameters<ST>[0];
const KNOWN = ['join', 'accepted', 'link_expired', 'password_reset', 'maintenance', 'space_closed'];
/**
 * A page's console words (`public.<what>.<page>`). A page the kernel adds later, unknown here, goes by its pack title
 * in the console's language (else the first language's), then by its id, and has no when or rule line.
 */
const said = (t: ST, what: 'page' | 'when' | 'rule', p: PublicDecl, locale: string) => {
  if (KNOWN.includes(p.page)) return t(`public.${what}.${p.page}` as Key);
  if (what !== 'page') return '';
  const title = p.parts.find((x) => x.part === 'title')?.pack;
  return (title && (title[locale] ?? Object.values(title)[0])) || p.page;
};

/**
 * The Public pages tab of Look & words (owner's board G1, 25 Dec; ADR 030 decision 13): the words of the pages people
 * see before they sign in, per language, beside an example on the phone. Only the words change: links, how long a
 * link works and its checks stay the kernel's. Every change is saved to the draft; Changes & publish makes it live.
 */
export function PublicPagesPage({ token, tenant, locale }: { token: string; tenant: string; locale: string }) {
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
  // A server that lists no public pages: the tab waits rather than offer words nobody reads.
  if (o.state === 'not-connected' || !o.data.public?.length)
    return (
      <div className="card note" data-state="not-connected">
        <p>{t('screens.not_connected')}</p>
        <SupportDetails names={[`GET ${OVERLAYS} (public)`]} />
      </div>
    );
  return <Pages o={o.data} setO={(d) => setO({ state: 'ok', data: d })} token={token} tenant={tenant} locale={locale} t={t} />;
}

function Pages({ o, setO, token, tenant, locale, t }: { o: Overlays; setO: (o: Overlays) => void; token: string; tenant: string; locale: string; t: ST }) {
  const pages = o.public ?? [];
  const [id, setId] = useState(pages[0].page);
  const [lang, setLang] = useState(o.languages.includes(locale) ? locale : o.languages[0]);
  const { save, error } = useDraftSave(token, tenant, o, setO, t);
  const n = changeCount(o.draft, o.live);
  const cur = pages.find((p) => p.page === id) ?? pages[0];
  const changed = (p: PublicDecl) => p.parts.some((x) => o.languages.some((l) => o.draft.labels[l]?.[x.key] !== undefined));
  return (
    <div className="screens public-pages">
      <header className="screens-head">
        <p className="muted">{t('public.lead')}</p>
        <a className={`btn ${n ? 'primary' : 'quiet'}`} href={agencyHash(tenant, 'publish')} data-testid="draft-count">
          {n === 0 ? t('screens.no_draft') : n === 1 ? t('screens.draft_count_one') : t('screens.draft_count', { n })}
        </a>
      </header>
      <div className="screens-body">
        <nav className="card public-list" aria-label={t('public.pages')}>
          {pages.map((p) => (
            <button key={p.page} type="button" className="question" aria-pressed={p.page === cur.page} onClick={() => setId(p.page)} data-page={p.page}>
              <b>{said(t, 'page', p, locale)}</b>
              <span className="muted small">{changed(p) ? t('public.changed') : said(t, 'when', p, locale)}</span>
            </button>
          ))}
        </nav>
        <Words key={cur.page} p={cur} o={o} lang={lang} setLang={setLang} locale={locale} t={t} save={save} />
      </div>
      {error && <p className="error" role="alert">{error}</p>}
    </div>
  );
}

function Words({ p, o, lang, setLang, locale, t, save }: { p: PublicDecl; o: Overlays; lang: string; setLang: (l: string) => void; locale: string; t: ST; save: (plan: (d: Doc) => Doc) => Promise<boolean> }) {
  const own = (key: string) => o.draft.labels[lang]?.[key];
  // only what was typed, per language and part: a field shows it, else the saved words, which follow every answer
  const [typed, setTyped] = useState<Record<string, string | undefined>>({});
  const at = (key: string) => `${lang} ${key}`;
  const text = (key: string) => typed[at(key)] ?? own(key) ?? '';
  const type = (key: string, v: string) => setTyped((x) => ({ ...x, [at(key)]: v }));
  const forget = (k: string, sent: string) => setTyped((x) => (x[k] === sent ? { ...x, [k]: undefined } : x));
  const sending = useRef(0);
  const shown = (x: PublicDecl['parts'][number]) => text(x.key) || x.pack[lang] || '';
  const commit = (key: string) => {
    const [l, k] = [lang, at(key)];
    const sent = typed[k];
    if (sent === undefined) return;
    const v = sent.trim() || undefined;
    if (v === own(key) && sending.current === 0) return forget(k, sent);
    sending.current += 1;
    void save((d) => setLabel(d, l, key, v)).then((ok) => ((sending.current -= 1), ok && forget(k, sent)));
  };
  const reset = () => {
    const l = lang;
    setTyped((x) => Object.fromEntries(Object.entries(x).filter(([k]) => !k.startsWith(`${l} `))));
    sending.current += 1; // a reset waits like any save: words typed back meanwhile are saved after it (review #122)
    void save((d) => p.parts.reduce((acc, x) => setLabel(acc, l, x.key, undefined), d)).then(() => (sending.current -= 1));
  };
  const part = (name: string) => p.parts.find((x) => x.part === name);
  const edited = p.parts.some((x) => own(x.key) !== undefined);
  return (
    <>
      <section className="card form-question" aria-labelledby="public-title">
        <div className="el-head">
          <h2 id="public-title">{said(t, 'page', p, locale)}</h2>
          <div className="pills" role="group" aria-label={t('screens.language')}>
            {o.languages.map((l) => (
              <button key={l} type="button" aria-pressed={l === lang} onClick={() => setLang(l)}>
                {l.toUpperCase()}
              </button>
            ))}
          </div>
        </div>
        {p.parts.map((x) => (
          <label key={x.key} className="lab">
            {t(`public.part.${x.part}` as Key)}
            {x.part === 'text' ? (
              <textarea rows={4} value={text(x.key)} placeholder={x.pack[lang]} onChange={(e) => type(x.key, e.target.value)} onBlur={() => commit(x.key)} />
            ) : (
              <input value={text(x.key)} placeholder={x.pack[lang]} onChange={(e) => type(x.key, e.target.value)} onBlur={() => commit(x.key)} />
            )}
          </label>
        ))}
        <p className="muted small">{said(t, 'rule', p, locale)}</p>
        <div className="moves">
          <button type="button" className="btn quiet" disabled={!edited} onClick={reset}>
            {t('public.reset')}
          </button>
        </div>
        <SupportDetails names={p.parts.map((x) => x.key)} />
      </section>
      <aside className="public-example" aria-label={t('public.example')}>
        <span className="muted small">{t('public.example')}</span>
        <div className="phone" data-testid="example">
          <b className="phone-title">{part('title') && shown(part('title')!)}</b>
          <span>{part('text') && shown(part('text')!)}</span>
          {part('button') && shown(part('button')!) && <span className="phone-button">{shown(part('button')!)}</span>}
        </div>
      </aside>
    </>
  );
}
