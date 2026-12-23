import { useEffect, useMemo, useState } from 'react';
import { loadOverlays, OVERLAYS, saveDraft, type Got } from './api';
import { screenStrings, type SKey, type ST } from './i18n';
import { changeCount, replaceWords, setTerm, SURFACES, termPairs, type Doc, type Overlays, type Surface, type TermDecl, type TermEntry } from './model';
import { SupportDetails } from './support';
import './screens.css';

/**
 * The tenant's Terminology page (ADR 030 decision 10, owner's design artboard 16): the agency's own word, singular
 * and plural, for each term the pack declares, per language and per surface. Order of what people read: the pack's
 * text, then this glossary, then a per-screen text (which wins). A preview shows a few pack texts with the replaced
 * word marked. Every change is saved to the draft; Changes & publish makes it live.
 */
export function TerminologyPage({ token, tenant, locale }: { token: string; tenant: string; locale: string }) {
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
  if (o.state === 'not-connected')
    return (
      <div className="card note" data-state="not-connected">
        <p>{t('screens.not_connected')}</p>
        <SupportDetails t={t} names={[`GET ${OVERLAYS}`]} />
      </div>
    );
  if (o.state === 'loading') return <p className="muted">{t('screens.loading')}</p>;
  if (o.state === 'error') return <p className="card error">{t('screens.error', { message: o.message })}</p>;
  // A server without the glossary answers no `terms`: a draft with terms would be refused, so the page waits.
  if (!o.data.terms)
    return (
      <div className="card note" data-state="not-connected">
        <p>{t('screens.not_connected')}</p>
        <SupportDetails t={t} names={[`GET ${OVERLAYS} (terms)`]} />
      </div>
    );
  return <Glossary o={o.data} setO={(d) => setO({ state: 'ok', data: d })} token={token} tenant={tenant} locale={locale} t={t} />;
}

function Glossary({ o, setO, token, tenant, locale, t }: { o: Overlays; setO: (o: Overlays) => void; token: string; tenant: string; locale: string; t: ST }) {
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
  const terms = o.terms ?? [];
  return (
    <div className="screens terminology">
      <header className="screens-head">
        <p className="muted">{t('terms.lead')}</p>
        <a className={`btn ${n ? 'primary' : 'quiet'}`} href={`#/tenant/${encodeURIComponent(tenant)}/publish`} data-testid="draft-count">
          {n === 0 ? t('screens.no_draft') : n === 1 ? t('screens.draft_count_one') : t('screens.draft_count', { n })}
        </a>
      </header>
      <div className="pills" role="group" aria-label={t('screens.language')}>
        {o.languages.map((l) => (
          <button key={l} type="button" className="chip" aria-pressed={l === lang} onClick={() => setLang(l)}>
            {l.toUpperCase()}
          </button>
        ))}
      </div>
      {terms.length === 0 && <p className="muted">{t('terms.none')}</p>}
      {terms.map((d) => (
        <Term key={`${d.id}.${lang}.${o.version}`} d={d} entry={o.draft.terms?.[d.id]} lang={lang} t={t} set={(e) => save(setTerm(o.draft, d.id, e))} />
      ))}
      {error && (
        <p className="error" role="alert">
          {t('screens.error', { message: error })}
        </p>
      )}
    </div>
  );
}

function Term({ d, entry, lang, t, set }: { d: TermDecl; entry: TermEntry | undefined; lang: string; t: ST; set: (e: TermEntry | null) => void }) {
  const pack = d.words[lang] ?? { one: d.id, other: d.id };
  const [one, setOne] = useState(entry?.words[lang]?.one ?? '');
  const [other, setOther] = useState(entry?.words[lang]?.other ?? '');
  const uses = entry?.uses ?? [...SURFACES];
  const incomplete = (one.trim() === '') !== (other.trim() === '');
  const commit = (u: Surface[] = uses) => {
    if (incomplete) return;
    const words = { ...(entry?.words ?? {}) };
    if (one.trim() && other.trim()) words[lang] = { one: one.trim(), other: other.trim() };
    else delete words[lang];
    set(Object.keys(words).length ? { uses: u, words } : null);
  };
  const toggle = (s: Surface) => {
    const u = uses.includes(s) ? uses.filter((x) => x !== s) : SURFACES.filter((x) => x === s || uses.includes(x));
    if (u.length > 0 && entry) commit(u);
  };
  const pairs = termPairs(d, entry, lang);
  return (
    <section className="card term" data-term={d.id}>
      <h2>
        {pack.one} <span className="muted small">/ {pack.other}</span>
      </h2>
      <div className="term-words">
        <label>
          {t('terms.one')}
          <input className={one ? 'own' : ''} value={one} placeholder={pack.one} onChange={(e) => setOne(e.target.value)} onBlur={() => commit()} />
        </label>
        <label>
          {t('terms.other')}
          <input className={other ? 'own' : ''} value={other} placeholder={pack.other} onChange={(e) => setOther(e.target.value)} onBlur={() => commit()} />
        </label>
        <button type="button" className="btn quiet" disabled={!entry} onClick={() => set(null)}>
          {t('terms.reset')}
        </button>
      </div>
      {incomplete && (
        <p className="error small" data-state="incomplete">
          {t('terms.both')}
        </p>
      )}
      <div className="audience" role="group" aria-label={t('terms.uses')}>
        <span>{t('terms.uses')}</span>
        {SURFACES.map((s) => (
          <button key={s} type="button" className="chip" aria-pressed={uses.includes(s)} disabled={!entry} onClick={() => toggle(s)}>
            {t(`terms.surface.${s}` as SKey)}
          </button>
        ))}
      </div>
      <ul className="term-samples" aria-label={t('terms.preview')}>
        {d.samples.map((x) => (
          <li key={x.key}>
            {replaceWords(x.pack[lang] ?? '', pairs).map((seg, i) => (seg.replaced ? <mark key={i}>{seg.text}</mark> : <span key={i}>{seg.text}</span>))}
          </li>
        ))}
      </ul>
    </section>
  );
}
