import { useEffect, useMemo, useState } from 'react';
import type { Got } from './api';
import { screenStrings, type ST } from './i18n';
import { LISTS, loadLists, loadValues, VALUES, type OptionList, type OptionValue, type Page } from './lists-api';
import { SupportDetails } from './support';
import './screens.css';

/** The second language a value is worded in; the first is the record's own `label` (what any other language shows). */
const OTHER = 'fr';
const named = (r: { label: string; labels?: Record<string, string> | null }, locale: string) => (locale === 'en' ? r.label : r.labels?.[locale] || r.label);

/** What `load` answers for `deps`; an answer that comes back after the page moved on (another agency, list) is dropped. */
function useLoaded<D>(load: () => Promise<Got<D>>, deps: unknown[]): Got<D> {
  const [got, setGot] = useState<Got<D>>({ state: 'loading' });
  useEffect(() => {
    let on = true;
    setGot({ state: 'loading' });
    void load().then((x) => on && setGot(x));
    return () => {
      on = false;
    };
  }, deps);
  return got;
}

const Failed = ({ message, read, t }: { message: string; read: string; t: ST }) => (
  <div className="card error" role="alert">
    <p>{t('lists.error', { message })}</p>
    <SupportDetails names={[`GET ${read}`]} />
  </div>
);

/**
 * The agency's Shared lists (bo-option-lists, owner's board F4, tab of Forms): the lists of choices its questions
 * offer, each value in order with its wording in English and French, the archived ones marked. Answers keep the
 * value's code, never its wording. These are records: a change will be saved at once, never through the draft.
 */
export function SharedListsPage({ token, tenant, locale }: { token: string; tenant: string; locale: string }) {
  const t = useMemo(() => screenStrings(locale), [locale]);
  const lists: Got<Page<OptionList>> = useLoaded(() => loadLists(token, tenant), [token, tenant]);
  const [pick, setPick] = useState('');
  if (lists.state === 'loading' || lists.state === 'not-connected') return <p className="muted">{t('screens.loading')}</p>;
  if (lists.state === 'error') return <Failed message={lists.message} read={LISTS} t={t} />;
  const items = lists.data.items;
  const current = items.find((l) => l.id === pick) ?? items.find((l) => l.status === 'active') ?? items[0];
  return (
    <div className="screens lists">
      <header className="screens-head">
        <p className="muted">{t('lists.lead')}</p>
      </header>
      <div className="screens-body">
        <nav className="card screen-list" aria-label={t('lists.yours')}>
          {items.length === 0 && <p className="muted">{t('lists.none')}</p>}
          {items.map((l) => (
            <button key={l.id} type="button" aria-current={l.id === current?.id ? 'page' : undefined} onClick={() => setPick(l.id)}>
              <span className="name">
                {named(l, locale)}
                {l.status === 'archived' && <span className="mark">{t('lists.archived')}</span>}
              </span>
            </button>
          ))}
        </nav>
        {current && <Values key={current.id} list={current} token={token} tenant={tenant} locale={locale} t={t} />}
      </div>
    </div>
  );
}

function Values({ list, token, tenant, locale, t }: { list: OptionList; token: string; tenant: string; locale: string; t: ST }) {
  const vals: Got<Page<OptionValue>> = useLoaded(() => loadValues(token, tenant, list.id), [token, tenant, list.id]);
  if (vals.state === 'loading' || vals.state === 'not-connected') return <p className="muted">{t('screens.loading')}</p>;
  if (vals.state === 'error') return <Failed message={vals.message} read={VALUES} t={t} />;
  const rows = vals.data.items;
  const archived = rows.filter((v) => v.status === 'archived');
  return (
    <section className="card values" aria-labelledby="list-title" data-list={list.code}>
      <h2 id="list-title">{named(list, locale)}</h2>
      {list.status === 'archived' && <p className="muted">{t('lists.list_archived')}</p>}
      <div className="table-wrap">
        <table className="values-table">
          <thead>
            <tr>
              <th scope="col">{t('lists.in_english')}</th>
              <th scope="col" lang={OTHER}>
                {t('lists.in_other')}
              </th>
              <th scope="col">{t('lists.state')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.length === 0 && (
              <tr>
                <td colSpan={3} className="muted">
                  {t('lists.no_values')}
                </td>
              </tr>
            )}
            {rows.map((v) => (
              <tr key={v.id} className={v.status === 'archived' ? 'off' : undefined} data-value={v.code}>
                <td>{v.label}</td>
                <td lang={OTHER}>{v.labels?.[OTHER] ?? ''}</td>
                <td>{v.status === 'archived' && <span className="chip">{t('lists.archived')}</span>}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {archived.length > 0 && (
        <p className="card note" data-testid="archived-note">
          {t(archived.length === 1 ? 'lists.archived_note_one' : 'lists.archived_note', { names: archived.map((v) => `“${v.label}”`).join(', ') })}
        </p>
      )}
      <p className="muted small">{t('lists.keeps_code')}</p>
      <SupportDetails names={[list.code, ...rows.map((v) => v.code)]} />
    </section>
  );
}
