import { useState, type ReactNode } from 'react';
import { looksOf, type FilterItem, type Offer } from './filters-model';
import type { SKey, ST } from './i18n';

const GROUPS = ['own', 'linked', 'count', 'lookup', 'agency'] as const;

/** Add a filter: the catalogue's entries by group, those already on the list left out, the ones it may not take shown
 * with why. */
export function Adder({ offers, taken, t, add }: { offers: Offer[]; taken: string[]; t: ST; add: (o: Offer) => void }) {
  const [pick, setPick] = useState('');
  const o = offers.find((x) => x.field === pick);
  const free = offers.filter((x) => !taken.includes(x.field));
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
      <button type="button" className="btn" disabled={!o} onClick={() => o && (add(o), setPick(''))}>
        {t('filters.add_button')}
      </button>
    </div>
  );
}

/** A list whose filters the agency chose: they replace the pack's, in this order. `back`: the pack's filters again. */
export function OwnBar({ items, offers, name, t, back, adder }: { items: FilterItem[]; offers: Offer[]; name: string; t: ST; back: () => void; adder: ReactNode }) {
  const word = (x: FilterItem) => offers.find((o) => o.field === x.field)?.label ?? x.field;
  const chip = (x: FilterItem) => (
    <span key={x.id} className="chip-pick" data-filter={x.id}>
      {word(x)}
    </span>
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
    </div>
  );
}
