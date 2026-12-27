import { useEffect, useMemo, useRef, useState } from 'react';
import { agencyHash } from '../routes';
import { loadOverlays, loadScreen, OVERLAYS, type Got } from './api';
import { useDraftSave } from './draft';
import { screenStrings, type ST } from './i18n';
import { VALUE_ENTITY } from './lists-api';
import { changeCount, entryOf, move, partialOrder, setEntry, setHidden, setLabel, type Doc, type Element, type ElementField, type FieldSource, type Overlays, type Screen } from './model';
import { screenName, SupportDetails } from './support';
import './screens.css';

/** Every form of a screen, depth first (a screen may hold several, each its own node). */
export function formsOf(e: Element, out: Element[] = []): Element[] {
  if (e.block === 'form') out.push(e);
  for (const c of e.children) formsOf(c, out);
  return out;
}

/** The Forms tab (board F1): a form's questions in order, everything about the chosen one beside them. Through the screen
 * overlays (ADR 030) a question is reworded per language, moved, or no longer asked (its answers kept), saved to the
 * draft that Changes & publish makes live. A question the pack needs (`required`: its own, or one a step requires) is
 * always asked. Who is asked waits for the agency's own rules; new questions, for the agency's own fields. */
export function FormsPage({ token, tenant, locale }: { token: string; tenant: string; locale: string }) {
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
  const { save, error } = useDraftSave(token, tenant, o, setO, t);
  const n = changeCount(o.draft, o.live);
  return (
    <div className="screens forms">
      <header className="screens-head">
        <p className="muted">{t('forms.lead')}</p>
        <a className={`btn ${n ? 'primary' : 'quiet'}`} href={agencyHash(tenant, 'publish')} data-testid="draft-count">
          {n === 0 ? t('screens.no_draft') : n === 1 ? t('screens.draft_count_one') : t('screens.draft_count', { n })}
        </a>
      </header>
      <label className="form-pick">
        {t('forms.which')}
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
      ) : formsOf(screen.data.elements).every((f) => f.fields.length === 0) ? (
        <p className="card note" data-testid="no-form">
          {t('forms.none')}
        </p>
      ) : (
        formsOf(screen.data.elements).filter((f) => f.fields.length > 0).map((f) => <Form key={`${route}.${f.id}`} form={f} s={screen.data} o={o} locale={locale} t={t} save={save} />)
      )}
      {error && (
        <p className="error" role="alert">{error}</p>
      )}
    </div>
  );
}

function Form({ form, s, o, locale, t, save }: { form: Element; s: Screen; o: Overlays; locale: string; t: ST; save: (plan: (d: Doc) => Doc) => Promise<boolean> }) {
  const entry = entryOf(o.draft, s.page, form.id);
  const names = form.fields.map((f) => f.name);
  const fields = partialOrder(form.fields, entry?.field_order, (f) => f.name);
  const [pick, setPick] = useState(fields[0]?.name ?? '');
  const cur = fields.find((f) => f.name === pick) ?? fields[0];
  const pack = (f: ElementField, lang: string) => (f.key && s.texts.find((x) => x.key === f.key)?.pack[lang]) || f.name;
  const word = (f: ElementField, lang: string) => (f.key && o.draft.labels[lang]?.[f.key]) || pack(f, lang);
  const edit = (change: Parameters<typeof setEntry>[3]) => save((d) => setEntry(d, s.page, form.id, change));
  const off = (f: ElementField) => entry?.hide_fields?.includes(f.name) ?? false;
  return (
    <div className="screens-body" data-form={form.id}>
      <section className="card form-questions" aria-label={t('forms.questions')}>
        <p className="muted small">{t('forms.hint')}</p>
        {fields.map((f) => (
          <button key={f.name} type="button" className={`question${off(f) ? ' off' : ''}`} aria-pressed={f.name === cur?.name} onClick={() => setPick(f.name)} data-question={f.name}>
            <b>
              {word(f, locale)}
              {f.required && ' *'}
            </b>
            {off(f) && <span className="el-note">{t('forms.not_asked')}</span>}
          </button>
        ))}
      </section>
      {cur && (
        <Question
          key={cur.name}
          f={cur}
          o={o}
          pack={pack}
          named={(n, lang) => word({ name: n, key: cur.source?.keys[n] ?? null, required: false, internal: false }, lang)}
          off={off(cur)}
          lastAsked={!off(cur) && fields.filter((f) => !off(f)).length === 1}
          first={fields[0]?.name === cur.name}
          last={fields[fields.length - 1]?.name === cur.name}
          locale={locale}
          t={t}
          rename={(lang, text) => save((d) => setLabel(d, lang, cur.key!, text))}
          shift={(by) => edit((x) => ({ ...x, field_order: move(names, x.field_order, cur.name, by) }))}
          ask={(yes) => edit((x) => ({ ...x, hide_fields: setHidden(names, x.hide_fields, cur.name, yes) }))}
        />
      )}
    </div>
  );
}

type QuestionProps = { f: ElementField; o: Overlays; pack: (f: ElementField, lang: string) => string; named: (name: string, lang: string) => string; off: boolean; lastAsked: boolean; first: boolean; last: boolean; locale: string; t: ST };
type QuestionActs = { rename: (lang: string, text: string | undefined) => Promise<boolean>; shift: (by: -1 | 1) => void; ask: (yes: boolean) => void };
function Question({ f, o, pack, named, off, lastAsked, first, last, locale, t, rename, shift, ask }: QuestionProps & QuestionActs) {
  const [lang, setLang] = useState(o.languages.includes(locale) ? locale : o.languages[0]);
  const own = f.key ? o.draft.labels[lang]?.[f.key] : undefined;
  // only what was typed, per language: the field shows it, else the saved words, which follow every answer
  const [typed, setTyped] = useState<Record<string, string | undefined>>({});
  const text = typed[lang] ?? own ?? '';
  const forget = (l: string, sent: string) => setTyped((x) => (x[l] === sent ? { ...x, [l]: undefined } : x));
  // while a save of these words waits, the words last answered are not yet what will be saved (review #97)
  const sending = useRef(0);
  const commit = () => {
    const [l, sent] = [lang, typed[lang]];
    if (sent === undefined) return;
    const x = sent.trim() || undefined;
    if (x === own && sending.current === 0) return forget(l, sent);
    sending.current += 1;
    void rename(l, x).then((ok) => ((sending.current -= 1), ok && forget(l, sent)));
  };
  return (
    <section className="card form-question" aria-labelledby="question-title">
      <div className="el-head">
        <h2 id="question-title">{t('forms.this_question')}</h2>
        <div className="pills" role="group" aria-label={t('screens.language')}>
          {o.languages.map((l) => (
            <button key={l} type="button" aria-pressed={l === lang} onClick={() => setLang(l)}>
              {l.toUpperCase()}
            </button>
          ))}
        </div>
      </div>
      <label className="lab">
        {t('forms.question')}
        <input value={text} placeholder={pack(f, lang)} disabled={!f.key} onChange={(e) => setTyped((x) => ({ ...x, [lang]: e.target.value }))} onBlur={commit} />
      </label>
      <p className="muted small">{t('forms.shared_words')}</p>
      <div className="sec">
        <h3>{t('forms.order')}</h3>
        <div className="moves">
          <button type="button" className="btn quiet" disabled={first} onClick={() => shift(-1)}>{t('forms.up')}</button>
          <button type="button" className="btn quiet" disabled={last} onClick={() => shift(1)}>{t('forms.down')}</button>
        </div>
      </div>
      <div className="sec">
        <h3>{t('forms.who')}</h3>
        <p>{t('forms.everyone')}</p>
        <p className="muted small">{t('forms.who_later')}</p>
      </div>
      <div className="sec">
        <h3>{t('forms.must')}</h3>
        <p data-testid="must">{f.required ? t('forms.must_yes') : t('forms.must_no')}</p>
      </div>
      <div className="sec">
        <h3>{t('forms.asked')}</h3>
        {f.required ? (
          <p className="el-note required">{t('forms.required_kept')}</p>
        ) : (
          <>
            {/* the apps ask every question of a form with none left (overlay.ts applyOverlay): keep one (review #102) */}
            <button type="button" className="btn quiet" disabled={lastAsked} onClick={() => ask(off)}>{off ? t('forms.ask_again') : t('forms.stop')}</button>
            {lastAsked && <p className="muted small">{t('forms.keep_one')}</p>}
          </>
        )}
        <p className="muted small">{t('forms.answers_kept')}</p>
      </div>
      {f.source && <Choices s={f.source} named={(n) => named(n, lang)} t={t} />}
      <SupportDetails names={[f.name, ...(f.key ? [f.key] : []), ...(f.source?.of ?? []), ...(f.source?.matches ?? [])]} />
    </section>
  );
}

/**
 * Where a question's choices come from, read-only (row bo-source-picker): the source is the pack's, declared on the
 * field (ADR 035), and an agency chooses its own only for its own fields (k-tenant-fields). Field names read by the
 * agency's words, else the pack's, from the label key the server sends beside them; the ids are under Details.
 */
function Choices({ s, named, t }: { s: FieldSource; named: (name: string) => string; t: ST }) {
  const list = (names: string[]) => names.map((n) => (n === '$roles' ? t('forms.source.roles') : named(n))).join(', ');
  const kind = s.kind === 'records' && s.of[0] === VALUE_ENTITY ? 'list' : s.kind;
  return (
    <div className="sec" data-testid="choices">
      <h3>{t('forms.source')}</h3>
      <p>{t(kind !== 'connector' ? `forms.source.${kind}` : s.of[0] === 'town' ? 'forms.source.connector.town' : 'forms.source.connector.address', { count: String(s.of.length) })}</p>
      {s.follows.length > 0 && <p>{t('forms.source.follows', { fields: list(s.follows) })}</p>}
      {s.fills.length > 0 && <p>{t('forms.source.fills', { fields: list(s.fills) })}</p>}
      {s.live_only && <p>{t('forms.source.live_only')}</p>}
      {s.other && <p>{t('forms.source.other', { field: named(s.other) })}</p>}
      <p className="muted small">{t('forms.source.later')}</p>
    </div>
  );
}

