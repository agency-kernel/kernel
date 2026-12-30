import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { agencyHash } from '../routes';
import { CATALOGUE, loadCatalogue, loadOverlays, loadScreen, loadValues, OVERLAYS, type Got } from './api';
import { addTo, blockOf, setItems, type Catalogue, type FilterItem, type Offer } from './filters-model';
import { Adder, OwnBar } from './filters-own';
import { useDraftSave } from './draft';
import { screenStrings, type ST } from './i18n';
import { changeCount, entryOf, move, partialOrder, setEntry, setHidden, setLabel, type Doc, type Element, type ElementField, type Overlays, type Screen } from './model';
import { screenName, SupportDetails } from './support';
import './screens.css';

/** The filter bars of a screen, depth first. */
export function filtersOf(e: Element, out: Element[] = []): Element[] {
  if (e.block === 'filters') out.push(e);
  for (const c of e.children) filtersOf(c, out);
  return out;
}

/** The Filters tab of Look & words (board L1): a list's filters as people see them, the chosen one's settings beside
 * them. Through the screen overlays (ADR 030) a pack filter is renamed per language, moved or taken off the list.
 * Adding one from the server's catalogue (ADR 039) gives the list its own filters, the pack's copied in first: each
 * with its look, place, devices and roles, saved to the draft that Changes & publish makes live. */
export function FiltersPage({ token, tenant, locale }: { token: string; tenant: string; locale: string }) {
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
  if (o.state === 'not-connected')
    return (
      <div className="card note" data-state="not-connected">
        <p>{t('screens.not_connected')}</p>
        <SupportDetails names={[`GET ${OVERLAYS}`]} />
      </div>
    );
  return <Editor o={o.data} setO={(d) => setO({ state: 'ok', data: d })} token={token} tenant={tenant} locale={locale} t={t} />;
}

function Editor({ o, setO, token, tenant, locale, t }: { o: Overlays; setO: (o: Overlays) => void; token: string; tenant: string; locale: string; t: ST }) {
  const [route, setRoute] = useState(o.screens[0]?.route ?? '');
  const [screen, setScreen] = useState<Got<Screen>>({ state: 'loading' });
  useEffect(() => {
    if (!route) return;
    let on = true;
    setScreen({ state: 'loading' });
    loadScreen(token, tenant, route, '', 'web', locale).then((x) => on && setScreen(x));
    return () => {
      on = false;
    };
  }, [token, route, locale]);
  const entity = screen.state === 'ok' ? screen.data.entity : '';
  const [cat, setCat] = useState<Got<Catalogue>>({ state: 'loading' });
  useEffect(() => {
    if (!entity) return;
    let on = true;
    setCat({ state: 'loading' });
    loadCatalogue(token, tenant, entity, locale).then((x) => on && setCat(x));
    return () => {
      on = false;
    };
  }, [token, tenant, entity, locale]);
  // As on the Forms tab: each change planned on the newest answer; a stale one re-read and said; message cleared per round.
  const { save, error } = useDraftSave(token, tenant, o, setO, t);
  const n = changeCount(o.draft, o.live);
  const name = screenName(o.screens.find((s) => s.route === route), locale, t);
  return (
    <div className="screens forms">
      <header className="screens-head">
        <p className="muted">{t('filters.lead')}</p>
        <a className={`btn ${n ? 'primary' : 'quiet'}`} href={agencyHash(tenant, 'publish')} data-testid="draft-count">
          {n === 0 ? t('screens.no_draft') : n === 1 ? t('screens.draft_count_one') : t('screens.draft_count', { n })}
        </a>
      </header>
      <label className="form-pick">
        {t('filters.which')}
        <select value={route} onChange={(e) => setRoute(e.target.value)}>
          {o.screens.map((s) => (
            <option key={s.route} value={s.route}>
              {screenName(s, locale, t)}
            </option>
          ))}
        </select>
      </label>
      {screen.state === 'loading' || screen.state === 'not-connected' ? (
        <p className="muted">{t('screens.loading')}</p>
      ) : screen.state === 'error' ? (
        <p className="card error">{t('screens.error', { message: screen.message })}</p>
      ) : filtersOf(screen.data.elements).length === 0 ? (
        <p className="card note" data-testid="no-filters">{t('filters.none')}</p>
      ) : (
        filtersOf(screen.data.elements).map((f) => (
          <Bar key={`${route}.${f.id}`} bar={f} s={screen.data} o={o} cat={cat} token={token} tenant={tenant} name={name} locale={locale} t={t} save={save} />
        ))
      )}
      {error && <p className="error" role="alert">{error}</p>}
    </div>
  );
}

type BarProps = { bar: Element; s: Screen; o: Overlays; cat: Got<Catalogue>; token: string; tenant: string; name: string; locale: string; t: ST; save: (plan: (d: Doc) => Doc) => Promise<boolean> };
function Bar(p: BarProps) {
  const { bar, s, o, cat, t, locale } = p;
  const own = blockOf(o.draft, s.page, bar.id);
  const offers = cat.state === 'ok' ? cat.data.filters : [];
  const [left, setLeft] = useState<string[]>([]);
  // a field's name as this agency's draft and pack give it: for a list's own filter, after its own name and the catalogue's
  const key = (field: string) => bar.fields.find((f) => f.name === field)?.key;
  const draftWord = (field: string) => o.draft.labels[locale]?.[key(field) ?? ''];
  const packWord = (field: string) => s.texts.find((x) => x.key === key(field))?.pack[locale] || field;
  // each change planned on the newest draft; a block taken away meanwhile is not made again by a late change
  const plan = (change: (items: FilterItem[]) => FilterItem[]) =>
    p.save((d) => {
      const now = blockOf(d, s.page, bar.id);
      return now ? setItems(d, s.page, bar.id, change(now.items)) : d;
    });
  const add = (x: Offer) =>
    void p.save((d) => {
      const got = addTo(d, s.page, bar.id, bar.fields, offers, x);
      // said by the add that copied the pack's filters; a later add copies none and leaves it said
      if (!blockOf(d, s.page, bar.id)) setLeft(got.left.map((f) => draftWord(f) ?? packWord(f)));
      return got.doc;
    });
  const ask = useMemo(() => (field: string) => loadValues(p.token, p.tenant, s.entity, field), [p.token, p.tenant, s.entity]);
  const adder = (taken: string[]) =>
    cat.state === 'ok' ? (
      <Adder offers={offers} taken={taken} token={p.token} tenant={p.tenant} entity={s.entity} t={t} add={add} />
    ) : cat.state === 'error' ? (
      <div className="muted small" role="status" data-testid="no-catalogue">
        {t('filters.no_catalogue')}
        <SupportDetails names={[`GET ${CATALOGUE}/${s.entity}`, cat.message]} />
      </div>
    ) : null;
  const back = () => void p.save((d) => setItems(d, s.page, bar.id, null));
  if (own)
    return (
      <>
        {left.length > 0 && <p className="card note" role="status">{t('filters.not_copied', { names: left.join(', ') })}</p>}
        <OwnBar items={own.items} offers={offers} loaded={cat.state === 'ok'} named={draftWord} packed={packWord} languages={o.languages} platforms={o.platforms ?? []} roles={o.roles ?? []} name={p.name} locale={locale} t={t} save={plan} back={back} adder={adder(own.items.map((x) => x.field))} ask={ask} />
      </>
    );
  return <PackBar {...p} adder={(shown) => adder(shown.map((f) => f.name))} />;
}

/** A list showing the pack's filters: renamed, moved or taken off through the node entry (ADR 030). */
function PackBar({ bar, s, o, name, locale, t, save, adder }: BarProps & { adder: (shown: ElementField[]) => ReactNode }) {
  const entry = entryOf(o.draft, s.page, bar.id);
  const names = bar.fields.map((f) => f.name);
  const all = partialOrder(bar.fields, entry?.field_order, (f) => f.name);
  const off = (f: ElementField) => entry?.hide_fields?.includes(f.name) ?? false;
  const shown = all.filter((f) => !off(f));
  const gone = all.filter(off);
  const [pick, setPick] = useState(all[0]?.name ?? '');
  const cur = all.find((f) => f.name === pick) ?? all[0];
  const pack = (f: ElementField, lang: string) => (f.key && s.texts.find((x) => x.key === f.key)?.pack[lang]) || f.name;
  const word = (f: ElementField) => (f.key && o.draft.labels[locale]?.[f.key]) || pack(f, locale);
  const edit = (change: Parameters<typeof setEntry>[3]) => save((d) => setEntry(d, s.page, bar.id, change));
  const chip = (f: ElementField) => (
    <button key={f.name} type="button" className="chip-pick" aria-pressed={f.name === cur?.name} onClick={() => setPick(f.name)} data-filter={f.name}>
      {word(f)}
    </button>
  );
  return (
    <div className="screens-body" data-bar={bar.id}>
      <section className="card form-questions" aria-label={t('filters.as_seen')}>
        <p className="muted small">{t('filters.hint', { list: name })}</p>
        <div className="list-frame">
          <b>{name}</b>
          <div className="chips" data-testid="shown">
            {shown.map(chip)}
          </div>
          {gone.length > 0 && (
            <div className="gone" data-testid="not-shown">
              <span className="muted small">{t('filters.not_shown')}</span>
              <div className="chips">{gone.map(chip)}</div>
            </div>
          )}
        </div>
        {adder(shown)}
      </section>
      {cur && (
        <Settings
          key={cur.name}
          f={cur}
          o={o}
          pack={pack}
          off={off(cur)}
          first={shown[0]?.name === cur.name}
          last={shown[shown.length - 1]?.name === cur.name}
          locale={locale}
          t={t}
          rename={(lang, text) => save((d) => setLabel(d, lang, cur.key!, text))}
          shift={(by) => edit((x) => ({ ...x, field_order: move(names.filter((n) => !x.hide_fields?.includes(n)), x.field_order, cur.name, by) }))}
          show={(yes) => edit((x) => ({ ...x, hide_fields: setHidden(names, x.hide_fields, cur.name, yes) }))}
        />
      )}
    </div>
  );
}

type SettingsProps = { f: ElementField; o: Overlays; pack: (f: ElementField, lang: string) => string; off: boolean; first: boolean; last: boolean; locale: string; t: ST };
function Settings({ f, o, pack, off, first, last, locale, t, rename, shift, show }: SettingsProps & { rename: (lang: string, text: string | undefined) => Promise<boolean>; shift: (by: -1 | 1) => void; show: (yes: boolean) => void }) {
  const [lang, setLang] = useState(o.languages.includes(locale) ? locale : o.languages[0]);
  const own = f.key ? o.draft.labels[lang]?.[f.key] : undefined;
  // only what was typed, per language: the field shows it, else the saved name, which follows every answer
  const [typed, setTyped] = useState<Record<string, string | undefined>>({});
  const text = typed[lang] ?? own ?? '';
  const forget = (l: string, sent: string) => setTyped((x) => (x[l] === sent ? { ...x, [l]: undefined } : x));
  const commit = () => {
    const [l, sent] = [lang, typed[lang]];
    if (sent === undefined) return;
    const x = sent.trim() || undefined;
    if (x === own) return forget(l, sent);
    void rename(l, x).then((ok) => ok && forget(l, sent));
  };
  return (
    <section className="card form-question" aria-labelledby="filter-title">
      <div className="el-head">
        <h2 id="filter-title">{t('filters.this_filter')}</h2>
        <div className="pills" role="group" aria-label={t('screens.language')}>
          {o.languages.map((l) => (
            <button key={l} type="button" aria-pressed={l === lang} onClick={() => setLang(l)}>
              {l.toUpperCase()}
            </button>
          ))}
        </div>
      </div>
      <label className="lab">
        {t('filters.name')}
        <input value={text} placeholder={pack(f, lang)} disabled={!f.key} onChange={(e) => setTyped((x) => ({ ...x, [lang]: e.target.value }))} onBlur={commit} />
      </label>
      <p className="muted small">{t('filters.shared_words')}</p>
      {!off && (
        <div className="moves">
          <button type="button" className="btn quiet" disabled={first} onClick={() => shift(-1)}>{t('filters.earlier')}</button>
          <button type="button" className="btn quiet" disabled={last} onClick={() => shift(1)}>{t('filters.later')}</button>
        </div>
      )}
      <div className="sec">
        <h3>{t('filters.who')}</h3>
        <p>{t('filters.who_now')}</p>
        <p className="muted small">{t('filters.never_more')}</p>
      </div>
      <div className="sec">
        <p className="muted small">{t('filters.later_settings')}</p>
      </div>
      <div className="sec">
        {off ? (
          <button type="button" className="btn" onClick={() => show(true)}>
            {t('filters.put_back')}
          </button>
        ) : (
          <>
            {/* the runtime shows every filter of a bar with none left (overlay.ts blockProps): keep one (review #101) */}
            <button type="button" className="btn" disabled={first && last} onClick={() => show(false)}>
              {t('filters.remove')}
            </button>
            {first && last && <p className="muted small">{t('filters.keep_one')}</p>}
          </>
        )}
      </div>
      <SupportDetails names={[f.name, ...(f.key ? [f.key] : [])]} />
    </section>
  );
}
