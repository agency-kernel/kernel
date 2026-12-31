import { useEffect, useState, type ReactNode } from 'react';
import { loadCost } from './api';
import { looksOf, opsFor, relook, reop, setItem, shift, type Cost, type FilterItem, type Offer } from './filters-model';
import { Values, type Ask } from './filters-values';
import type { SKey, ST } from './i18n';
import { SupportDetails } from './support';

const GROUPS = ['own', 'linked', 'count', 'lookup', 'agency'] as const;
const device = (t: ST, d: string) => (d === 'web' ? t('screens.desktop') : d === 'mobile' ? t('screens.phone') : d);

/**
 * Add a filter: the catalogue's entries by group, those already on the list left out, the ones it may not take shown
 * with why. A field the list does not take yet is timed on the agency's own data first: one that is too slow cannot
 * be added (a publish would refuse it), a slow one says so.
 */
export function Adder({ offers, taken, token, tenant, entity, t, add }: { offers: Offer[]; taken: string[]; token: string; tenant: string; entity: string; t: ST; add: (o: Offer) => void }) {
  const [pick, setPick] = useState('');
  const [cost, setCost] = useState<Cost | 'asking' | 'unknown'>(null);
  const o = offers.find((x) => x.field === pick);
  useEffect(() => {
    if (!o || o.declared) return setCost(null);
    let on = true;
    setCost('asking');
    loadCost(token, tenant, entity, o.field).then((g) => on && setCost(g.state === 'ok' ? g.data.cost : 'unknown'));
    return () => {
      on = false;
    };
  }, [o, token, tenant, entity]);
  const free = offers.filter((x) => !taken.includes(x.field));
  if (free.length === 0) return <p className="muted small" data-testid="add-filter">{t('filters.nothing_to_add')}</p>;
  const name = (x: Offer) => (x.through ? `${x.through}: ${x.label}` : x.label);
  return (
    <div className="sec filter-add" data-testid="add-filter">
      <label className="lab">
        {t('filters.add')}
        <select value={pick} onChange={(e) => setPick(e.target.value)}>
          <option value="">{t('filters.add_pick')}</option>
          {GROUPS.filter((g) => free.some((x) => x.group === g)).map((g) => (
            <optgroup key={g} label={t(`filters.group.${g}` as SKey)}>
              {free.filter((x) => x.group === g).map((x) => (
                <option key={x.field} value={x.field} disabled={!!x.refused || looksOf(x).length === 0}>
                  {x.refused ? t(`filters.refused.${x.refused}` as SKey, { name: name(x) }) : name(x)}
                </option>
              ))}
            </optgroup>
          ))}
        </select>
      </label>
      {o?.internal && <p className="muted small">{t('filters.internal')}</p>}
      {cost === 'slow' && <p className="note small" role="status">{t('filters.cost_slow')}</p>}
      {cost === 'refused' && <p className="error small" role="status">{t('filters.cost_refused')}</p>}
      {cost === 'unknown' && <p className="muted small" role="status">{t('filters.cost_unknown')}</p>}
      <button type="button" className="btn" disabled={!o || cost === 'asking' || cost === 'refused'} onClick={() => o && (add(o), setPick(''))}>
        {t('filters.add_button')}
      </button>
    </div>
  );
}

/** A change planned on the block's newest items (as every tab plans on the newest draft). */
type Save = (plan: (items: FilterItem[]) => FilterItem[]) => Promise<boolean>;

type OwnProps = {
  items: FilterItem[];
  offers: Offer[];
  /** The catalogue was read: only then is a filter it lacks one that cannot be used any more. */
  loaded: boolean;
  /** The field's name in this agency's draft, and the pack's (the catalogue's comes between). */
  named: (field: string) => string | undefined;
  packed: (field: string) => string;
  languages: string[];
  platforms: string[];
  roles: string[];
  name: string;
  locale: string;
  t: ST;
  save: Save;
  back: () => void;
  adder: ReactNode;
  ask: Ask;
};
/** A list whose filters the agency chose: they replace the pack's, in this order, shown or under More filters.
 * `back`: the pack's filters again. */
export function OwnBar({ items, offers, loaded, named, packed, languages, platforms, roles, name, locale, t, save, back, adder, ask }: OwnProps) {
  const [pick, setPick] = useState(items[0]?.id ?? '');
  const cur = items.find((x) => x.id === pick) ?? items[0];
  const offer = (x: FilterItem) => offers.find((o) => o.field === x.field);
  const word = (x: FilterItem) => x.labels?.[locale] ?? named(x.field) ?? offer(x)?.label ?? packed(x.field);
  const chip = (x: FilterItem) => (
    <button key={x.id} type="button" className="chip-pick" aria-pressed={x.id === cur?.id} onClick={() => setPick(x.id)} data-filter={x.id}>
      {word(x)}
    </button>
  );
  const more = items.filter((x) => x.place === 'more');
  return (
    <div className="screens-body" data-own="true">
      <section className="card form-questions" aria-label={t('filters.as_seen')}>
        <p className="muted small">{t('filters.own_lead', { list: name })}</p>
        <div className="list-frame">
          <b>{name}</b>
          <div className="chips" data-testid="shown">
            {items.filter((x) => x.place !== 'more').map(chip)}
          </div>
          {more.length > 0 && (
            <div className="gone" data-testid="more">
              <span className="muted small">{t('filters.more')}</span>
              <div className="chips">{more.map(chip)}</div>
            </div>
          )}
        </div>
        {adder}
        <button type="button" className="btn quiet" onClick={back}>
          {t('filters.back_to_pack')}
        </button>
      </section>
      {cur && (
        <Item key={cur.id} x={cur} o={offer(cur)} loaded={loaded} only={items.length === 1} first={items[0].id === cur.id} last={items[items.length - 1].id === cur.id} languages={languages} platforms={platforms} roles={roles} word={word} locale={locale} t={t} ask={ask}
          set={(change) => save((now) => setItem(now, cur.id, change))}
          move={(by) => save((now) => shift(now, cur.id, by))}
          remove={() => save((now) => (now.length > 1 ? now.filter((x) => x.id !== cur.id) : now))}
        />
      )}
    </div>
  );
}

type ItemProps = { x: FilterItem; o: Offer | undefined; loaded: boolean; only: boolean; first: boolean; last: boolean; languages: string[]; platforms: string[]; roles: string[]; word: (x: FilterItem) => string; locale: string; t: ST; ask: Ask };
function Item({ x, o, loaded, only, first, last, languages, platforms, roles, word, locale, t, ask, set, move, remove }: ItemProps & { set: (c: (x: FilterItem) => FilterItem) => Promise<boolean>; move: (by: -1 | 1) => void; remove: () => void }) {
  const [lang, setLang] = useState(languages.includes(locale) ? locale : languages[0]);
  const [typed, setTyped] = useState<Record<string, string | undefined>>({});
  const commit = () => {
    const [l, sent] = [lang, typed[lang]];
    if (sent === undefined) return;
    const text = sent.trim();
    // the typed name stays in the box until it is saved: a refused save must not lose it
    void set((y) => {
      const labels = { ...(y.labels ?? {}) };
      if (text) labels[l] = text;
      else delete labels[l];
      return { ...y, labels };
    }).then((ok) => ok && setTyped((y) => (y[l] === sent ? { ...y, [l]: undefined } : y)));
  };
  // what the control says is read now: the change is planned later, on the newest draft, when the control is reset
  const look = (l: string) => set((y) => (o ? relook(y, o, l) : { ...y, look: l }));
  const op = (v: string) => set((y) => reop(y, v));
  const place = (p: 'more' | 'shown') => set((y) => ({ ...y, place: p }));
  const looks = o ? [...new Set([...looksOf(o), x.look])] : [x.look];
  const ops = o ? opsFor(o, x.look) : [x.op];
  const toggle = (k: 'devices' | 'roles', v: string, on: boolean) => set((y) => ({ ...y, [k]: on ? [...(y[k] ?? []), v] : (y[k] ?? []).filter((z) => z !== v) }));
  const ticks = (k: 'devices' | 'roles', all: string[], label: (v: string) => string) => (
    <fieldset className="filter-ticks">
      {all.map((v) => (
        <label key={v} className="check">
          <input type="checkbox" checked={x[k]?.includes(v) ?? false} onChange={(e) => toggle(k, v, e.target.checked)} />
          {label(v)}
        </label>
      ))}
    </fieldset>
  );
  return (
    <section className="card form-question" aria-labelledby="filter-title">
      <div className="el-head">
        <h2 id="filter-title">{t('filters.this_filter')}</h2>
        <div className="pills" role="group" aria-label={t('screens.language')}>
          {languages.map((l) => (
            <button key={l} type="button" aria-pressed={l === lang} onClick={() => setLang(l)}>
              {l.toUpperCase()}
            </button>
          ))}
        </div>
      </div>
      <label className="lab">
        {t('filters.name')}
        <input value={typed[lang] ?? x.labels?.[lang] ?? ''} placeholder={lang === locale ? word({ ...x, labels: undefined }) : ''} onChange={(e) => setTyped((y) => ({ ...y, [lang]: e.target.value }))} onBlur={commit} />
      </label>
      {!o && loaded && <p className="error small">{t('filters.gone', { name: word(x) })}</p>}
      <label className="lab">
        {t('filters.look')}
        <select value={x.look} onChange={(e) => look(e.target.value)}>
          {looks.map((l) => (
            <option key={l} value={l}>{t(`filters.look.${l}` as SKey)}</option>
          ))}
        </select>
      </label>
      {ops.length > 1 && (
        <label className="lab">
          {t('filters.op')}
          <select value={x.op} onChange={(e) => op(e.target.value)}>
            {ops.map((op) => (
              <option key={op} value={op}>{t(`filters.op.${op}` as SKey)}</option>
            ))}
          </select>
        </label>
      )}
      {o && <Values x={x} o={o} ask={ask} t={t} set={set} />}
      <label className="check">
        <input type="checkbox" checked={x.place === 'more'} onChange={(e) => place(e.target.checked ? 'more' : 'shown')} />
        {t('filters.under_more')}
      </label>
      <div className="moves">
        <button type="button" className="btn quiet" disabled={first} onClick={() => move(-1)}>{t('filters.earlier')}</button>
        <button type="button" className="btn quiet" disabled={last} onClick={() => move(1)}>{t('filters.later')}</button>
      </div>
      <div className="sec" data-testid="devices">
        <h3>{t('filters.devices')}</h3>
        {ticks('devices', platforms, (d) => device(t, d))}
        <p className="muted small">{t('filters.devices_none')}</p>
      </div>
      <div className="sec" data-testid="roles">
        <h3>{t('filters.who')}</h3>
        {ticks('roles', roles, (r) => r)}
        <p className="muted small">{t('filters.roles_none')}</p>
        <p className="muted small">{t('filters.never_more')}</p>
        {o?.internal && <p className="muted small">{t('filters.internal')}</p>}
      </div>
      <div className="sec">
        <button type="button" className="btn" disabled={only} onClick={remove}>
          {t('filters.remove')}
        </button>
        {only && <p className="muted small">{t('filters.keep_own_one')}</p>}
      </div>
      <SupportDetails names={[x.id, x.field]} />
    </section>
  );
}
