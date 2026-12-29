import { useEffect, useState, type ReactNode } from 'react';
import { loadCost } from './api';
import { looksOf, shift, type Cost, type FilterItem, type Offer } from './filters-model';
import type { SKey, ST } from './i18n';
import { SupportDetails } from './support';

const GROUPS = ['own', 'linked', 'count', 'lookup', 'agency'] as const;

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
type Save = (plan: (items: FilterItem[]) => FilterItem[]) => void;

type OwnProps = {
  items: FilterItem[];
  offers: Offer[];
  /** The catalogue was read: only then is a filter it lacks one that cannot be used any more. */
  loaded: boolean;
  /** The field's name in this agency's draft, and the pack's (the catalogue's comes between). */
  named: (field: string) => string | undefined;
  packed: (field: string) => string;
  name: string;
  t: ST;
  save: Save;
  back: () => void;
  adder: ReactNode;
};
/** A list whose filters the agency chose: they replace the pack's, in this order. `back`: the pack's filters again. */
export function OwnBar({ items, offers, loaded, named, packed, name, t, save, back, adder }: OwnProps) {
  const [pick, setPick] = useState(items[0]?.id ?? '');
  const cur = items.find((x) => x.id === pick) ?? items[0];
  const offer = (x: FilterItem) => offers.find((o) => o.field === x.field);
  const word = (x: FilterItem) => named(x.field) ?? offer(x)?.label ?? packed(x.field);
  const chip = (x: FilterItem) => (
    <button key={x.id} type="button" className="chip-pick" aria-pressed={x.id === cur?.id} onClick={() => setPick(x.id)} data-filter={x.id}>
      {word(x)}
    </button>
  );
  return (
    <div className="screens-body" data-own="true">
      <section className="card form-questions" aria-label={t('filters.as_seen')}>
        <p className="muted small">{t('filters.own_lead', { list: name })}</p>
        <div className="list-frame">
          <b>{name}</b>
          <div className="chips" data-testid="shown">
            {items.map(chip)}
          </div>
        </div>
        {adder}
        <button type="button" className="btn quiet" onClick={back}>
          {t('filters.back_to_pack')}
        </button>
      </section>
      {cur && (
        <Item key={cur.id} x={cur} o={offer(cur)} loaded={loaded} only={items.length === 1} first={items[0].id === cur.id} last={items[items.length - 1].id === cur.id} word={word} t={t}
          move={(by) => save((now) => shift(now, cur.id, by))}
          remove={() => save((now) => (now.length > 1 ? now.filter((x) => x.id !== cur.id) : now))}
        />
      )}
    </div>
  );
}

type ItemProps = { x: FilterItem; o: Offer | undefined; loaded: boolean; only: boolean; first: boolean; last: boolean; word: (x: FilterItem) => string; t: ST };
function Item({ x, o, loaded, only, first, last, word, t, move, remove }: ItemProps & { move: (by: -1 | 1) => void; remove: () => void }) {
  return (
    <section className="card form-question" aria-labelledby="filter-title">
      <div className="el-head">
        <h2 id="filter-title">{t('filters.this_filter')}</h2>
      </div>
      <p>
        <b>{word(x)}</b>
      </p>
      {!o && loaded && <p className="error small">{t('filters.gone', { name: word(x) })}</p>}
      <div className="moves">
        <button type="button" className="btn quiet" disabled={first} onClick={() => move(-1)}>{t('filters.earlier')}</button>
        <button type="button" className="btn quiet" disabled={last} onClick={() => move(1)}>{t('filters.later')}</button>
      </div>
      <div className="sec">
        <h3>{t('filters.who')}</h3>
        <p>{t('filters.who_now')}</p>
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
