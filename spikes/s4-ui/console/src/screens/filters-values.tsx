import { useEffect, useState } from 'react';
import type { Got } from './api';
import { many, modesOf, startOf, type FilterItem, type Offer, type Value } from './filters-model';
import type { SKey, ST } from './i18n';

/** The values of `field` some row the agency sees holds (the server's first page, the most used first). */
export type Ask = (field: string) => Promise<Got<{ values: Value[]; more: boolean }>>;
type Props = { x: FilterItem; o: Offer; ask: Ask; t: ST; set: (c: (x: FilterItem) => FilterItem) => Promise<boolean> };
const CHOOSE = ['chips', 'list', 'search'];

/** Which values a filter shows (all, or those in use), what it starts with, and whether it is locked (ADR 039 decision
 * 8: on the screen only). Each change reads the control now, planned on the newest draft. */
export function Values({ x, o, ask, t, set }: Props) {
  const modes = modesOf(o, x.look);
  const choosing = CHOOSE.includes(x.look) && (many(x.op) || x.op === 'eq');
  // picked values are kept as stored (picking them comes later), and only they can start it
  const picked = typeof x.values === 'object' ? x.values.pick : null;
  // the route lists an own field of the list, never a linked or agency one; before its filter is published only to
  // whoever may publish the agency's filters (ADR 039), so anyone else is told why the values do not show
  const asks = choosing && !picked && o.group === 'own' && !x.field.includes('.');
  const boxes = asks || (choosing && !!picked);
  const [got, setGot] = useState<Got<{ values: Value[]; more: boolean }> | null>(null);
  useEffect(() => {
    if (!asks) return;
    let on = true;
    void ask(x.field).then((g) => on && setGot(g));
    return () => {
      on = false;
    };
  }, [ask, x.field, asks]);
  const start = startOf(x);
  const has = x.default !== undefined;
  const found = got?.state === 'ok' ? got.data.values : [];
  const [typed, setTyped] = useState<string | undefined>(undefined);
  const commit = () => {
    const sent = typed;
    if (sent === undefined) return;
    // what was typed stays in the box until it is saved: a refused save must not lose it
    void set((y) => ({ ...y, default: sent.trim() || undefined })).then((ok) => ok && setTyped((z) => (z === sent ? undefined : z)));
  };
  // a stored start value is drawn whether or not it is in the server's page, so it can be seen and taken off
  const shown = [...new Set(picked ? [...picked, ...start] : [...start, ...found.map((v) => v.value)])];
  const name = (v: string) => found.find((y) => y.value === v)?.label ?? v;
  const begin = (v: string, on: boolean) =>
    void set((y) => ({ ...y, default: many(y.op) ? (on ? [...startOf(y), v] : startOf(y).filter((z) => z !== v)) : on ? v : undefined }));
  const said = got?.state === 'error' ? (got.message === 'list.not_filterable' ? 'filters.values_later' : 'filters.values_error') : null;
  return (
    <div className="sec" data-testid="values">
      {(modes.length > 1 || picked) && (
        <label className="lab">
          {t('filters.values')}
          <select value={picked ? 'pick' : typeof x.values === 'string' ? x.values : 'all'} onChange={(e) => ((v) => void set((y) => ({ ...y, values: v })))(e.target.value as 'all' | 'in_use')}>
            {modes.map((m) => (
              <option key={m} value={m}>{t(`filters.values.${m}` as SKey)}</option>
            ))}
            {picked && <option value="pick" disabled>{t('filters.values.pick')}</option>}
          </select>
        </label>
      )}
      <h3>{t('filters.start')}</h3>
      {boxes && (
        <fieldset className="filter-ticks" data-testid="start">
          {shown.map((v) => (
            <label key={v} className="check">
              <input type="checkbox" checked={start.includes(v)} onChange={(e) => begin(v, e.target.checked)} />
              {name(v)}
            </label>
          ))}
          {said && <p className="muted small" role="status">{t(said)}</p>}
          {got?.state === 'ok' && shown.length === 0 && <p className="muted small">{t('filters.values_none')}</p>}
          {got?.state === 'ok' && got.data.more && <p className="muted small">{t('filters.values_more')}</p>}
        </fieldset>
      )}
      {x.look === 'yes_no' && (
        <select aria-label={t('filters.start')} value={String(x.default ?? '')} onChange={(e) => ((v) => void set((y) => ({ ...y, default: v ? v === 'true' : undefined })))(e.target.value)}>
          <option value="">{t('filters.start_none')}</option>
          <option value="true">{t('filters.start_yes')}</option>
          <option value="false">{t('filters.start_no')}</option>
        </select>
      )}
      {x.look === 'text' && (
        <input aria-label={t('filters.start')} value={typed ?? start[0] ?? ''} onChange={(e) => setTyped(e.target.value)} onBlur={commit} />
      )}
      {!boxes && !['yes_no', 'text'].includes(x.look) && <p className="muted small">{t(has ? 'filters.start_kept' : 'filters.start_later')}</p>}
      <label className="check">
        <input type="checkbox" checked={!!x.locked} disabled={!has && !x.locked} onChange={(e) => ((on) => void set((y) => ({ ...y, locked: on })))(e.target.checked)} />
        {t('filters.locked')}
      </label>
      <p className="muted small">{t(has ? 'filters.locked_note' : 'filters.locked_needs_start')}</p>
    </div>
  );
}
