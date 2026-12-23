import { useEffect, useMemo, useState } from 'react';
import { loadOverlays, loadScreen, OVERLAYS, saveDraft, type Got } from './api';
import { Elements } from './elements';
import { screenName, SupportDetails } from './support';
import { screenStrings, type ST } from './i18n';
import {
  changeCount,
  fieldIndex,
  narrowPreview,
  type Doc,
  type Overlays,
  type PreviewNode,
  type Screen,
} from './model';
import './screens.css';

/**
 * The tenant's Screens & texts page (ADR 030, owner's design 21 Dec): rename what people read, hide what the agency
 * does not use and set the order. Audience is a filter (chips), never a copy per role; a live preview of the selected
 * screen per role, device and language; the draft counter leads to Changes & publish. Every change is saved to the
 * draft at once; nothing here widens access (the server applies the overlay after access rules).
 */
export function ScreensPage({ token, tenant, locale }: { token: string; tenant: string; locale: string }) {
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
  return <Screens o={o.data} setO={(d) => setO({ state: 'ok', data: d })} token={token} tenant={tenant} locale={locale} t={t} />;
}

function Screens({ o, setO, token, tenant, locale, t }: { o: Overlays; setO: (o: Overlays) => void; token: string; tenant: string; locale: string; t: ST }) {
  const [route, setRoute] = useState(o.screens[0]?.route ?? '');
  const [role, setRole] = useState(''); // '': all roles
  const [platform, setPlatform] = useState<'web' | 'mobile'>('web');
  const [lang, setLang] = useState(o.languages.includes(locale) ? locale : o.languages[0]);
  const [screen, setScreen] = useState<Got<Screen>>({ state: 'loading' });
  const [error, setError] = useState('');
  useEffect(() => {
    let on = true;
    loadScreen(token, route, role, platform, lang).then((x) => on && setScreen(x));
    return () => {
      on = false;
    };
  }, [token, route, role, platform, lang, o.version]);
  const save = async (draft: Doc) => {
    const r = await saveDraft(token, tenant, o, draft);
    if (r.state === 'ok') {
      setError('');
      setO(r.data);
    } else if (r.state === 'error') setError(r.message);
  };
  const changed = (page: string) =>
    JSON.stringify(o.draft.nodes?.filter((e) => e.page === page) ?? []) !== JSON.stringify(o.live.nodes?.filter((e) => e.page === page) ?? []) ||
    o.screens.find((x) => x.page === page)?.draft_changed === true;
  const n = changeCount(o.draft, o.live);
  return (
    <div className="screens">
      <header className="screens-head">
        <p className="muted">{t('screens.lead')}</p>
        <a className={`btn ${n ? 'primary' : 'quiet'}`} href={`#/tenant/${encodeURIComponent(tenant)}/publish`} data-testid="draft-count">
          {n === 0 ? t('screens.no_draft') : n === 1 ? t('screens.draft_count_one') : t('screens.draft_count', { n })}
        </a>
      </header>
      {o.stale.length > 0 && (
        <div className="card note" role="note" data-state="stale">
          <p>{o.stale.length === 1 ? t('screens.stale_one') : t('screens.stale', { n: o.stale.length })}</p>
          <SupportDetails t={t} names={o.stale} />
        </div>
      )}
      {(o.roles?.length ?? 0) > 0 && (
        <div className="audience" role="group" aria-label={t('screens.audience')}>
          <span>{t('screens.audience')}</span>
          {['', ...(o.roles ?? [])].map((r) => (
            <button key={r || 'all'} type="button" className="chip" aria-pressed={r === role} onClick={() => setRole(r)}>
              {r || t('screens.all_roles')}
            </button>
          ))}
          <span className="muted small">{t('screens.audience_note')}</span>
        </div>
      )}
      <div className="screens-body">
        <nav className="card screen-list" aria-label={t('screens.list')}>
          {o.screens.map((s) => (
            <button key={s.route} type="button" aria-current={s.route === route ? 'page' : undefined} onClick={() => setRoute(s.route)} data-route={s.route}>
              <span className="name">
                <span>{screenName(s, locale, t)}</span>
                {changed(s.page) && <span className="mark">{t('screens.changed')}</span>}
              </span>
            </button>
          ))}
        </nav>
        {screen.state === 'ok' ? (
          <Editor s={screen.data} o={o} name={screenName(o.screens.find((x) => x.route === route), locale, t)} lang={lang} setLang={setLang} role={role} platform={platform} setPlatform={setPlatform} save={save} t={t} />
        ) : (
          <p className="muted">{screen.state === 'error' ? t('screens.error', { message: screen.message }) : t('screens.loading')}</p>
        )}
      </div>
      {error && (
        <p className="error" role="alert">
          {t('screens.error', { message: error })}
        </p>
      )}
    </div>
  );
}

function Editor(p: {
  s: Screen;
  o: Overlays;
  name: string;
  lang: string;
  setLang: (l: string) => void;
  role: string;
  platform: 'web' | 'mobile';
  setPlatform: (p: 'web' | 'mobile') => void;
  save: (d: Doc) => void;
  t: ST;
}) {
  const { s, o, lang, t } = p;
  const [sel, setSel] = useState('');
  const keys = useMemo(() => fieldIndex(s.elements), [s.elements]);
  const preview = narrowPreview(s.preview, s.page, o.draft, lang, keys);
  return (
    <>
      <section className="card preview-card" aria-label={t('screens.preview')}>
        <div className="toolbar">
          <span>{t('screens.preview_as', { role: p.role || t('screens.all_roles') })}</span>
          <div className="pills" role="group" aria-label={t('screens.platform')}>
            {(['web', 'mobile'] as const).filter((x) => !o.platforms || o.platforms.includes(x)).map((x) => (
              <button key={x} type="button" aria-pressed={p.platform === x} onClick={() => p.setPlatform(x)}>
                {t(x === 'web' ? 'screens.desktop' : 'screens.phone')}
              </button>
            ))}
          </div>
          <div className="pills" role="group" aria-label={t('screens.language')}>
            {o.languages.map((l) => (
              <button key={l} type="button" aria-pressed={l === lang} onClick={() => p.setLang(l)}>
                {l.toUpperCase()}
              </button>
            ))}
          </div>
        </div>
        <div className={`frame ${p.platform}`} data-testid="preview">
          <Preview n={preview} sel={sel} setSel={setSel} t={t} />
        </div>
        <span className="muted small">{t('screens.preview_hint')}</span>
      </section>
      <Elements s={s} name={p.name} draft={o.draft} lang={lang} role={p.role} sel={sel} setSel={setSel} save={p.save} t={t} />
    </>
  );
}

function Preview({ n, sel, setSel, t }: { n: PreviewNode; sel: string; setSel: (id: string) => void; t: ST }) {
  const kids = n.children.map((c) => <Preview key={c.id} n={c} sel={sel} setSel={setSel} t={t} />);
  const pick = (f: string) => (
    <button type="button" className={`pick${sel === `${n.id}.${f}` ? ' on' : ''}`} onClick={() => setSel(`${n.id}.${f}`)}>
      {n.fields.find((x) => x.name === f)?.label}
    </button>
  );
  if (n.block === 'table')
    return (
      <div className="pv-table" data-node={n.id}>
        <table>
          <thead>
            <tr>
              {n.fields.map((f) => (
                <th key={f.name} data-field={f.name}>
                  {pick(f.name)}
                  {f.internal && <span title={t('screens.field.internal')}> 🔒</span>}
                </th>
              ))}
            </tr>
          </thead>
        </table>
      </div>
    );
  if (n.block === 'form' || n.block === 'detail' || n.block === 'filters')
    return (
      <div className={`pv-${n.block}`} data-node={n.id}>
        {n.fields.map((f) => (
          <div key={f.name} className="pv-field" data-field={f.name}>
            {pick(f.name)}
            {f.internal && <span title={t('screens.field.internal')}>🔒</span>}
          </div>
        ))}
      </div>
    );
  return (
    <div className={`pv-${n.block === 'split' ? 'split' : 'stack'}`} data-node={n.id}>
      {kids}
    </div>
  );
}
