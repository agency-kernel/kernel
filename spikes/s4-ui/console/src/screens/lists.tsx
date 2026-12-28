import type { Got } from './api';
import { screenStrings, type ST } from './i18n';
import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { PAGE_ROWS, Pager } from './pager';
import { allValues, codeOf, createValue, freeCode, LISTS, loadLists, loadValues, neighbour, patchValue, reorder, valueCommand, VALUES, type OptionList, type OptionValue, type Page } from './lists-api';
import { SupportDetails } from './support';
import './screens.css';

/** The second language a value is worded in; the first is the record's own `label` (what any other language shows). */
const OTHER = 'fr';
const named = (r: { label: string; labels?: Record<string, string> | null }, locale: string) => (locale === 'en' ? r.label : r.labels?.[locale] || r.label);

/**
 * What `load` answers for `deps`; an answer that comes back after the page moved on (another agency, list) is dropped.
 * A new `again` (another page, a change saved) reads once more and keeps what is shown until the answer comes (no "loading", the inputs stay).
 */
function useLoaded<D>(load: () => Promise<Got<D>>, deps: unknown[], again: number | string = 0): Got<D> {
  const [got, setGot] = useState<Got<D>>({ state: 'loading' });
  const key = JSON.stringify(deps);
  const last = useRef(key);
  useEffect(() => {
    let on = true;
    if (last.current !== key) setGot({ state: 'loading' });
    last.current = key;
    void load().then((x) => on && setGot(x));
    return () => {
      on = false;
    };
  }, [key, again]);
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
 * offer, each value in order with its wording in English and French, the archived ones marked. A value is added,
 * renamed in each language, put in order, archived and brought back. Answers keep the value's code, never its wording. These are records: a
 * change is saved at once, never through the draft. Only a manager may change them; everyone else reads them.
 */
export function SharedListsPage({ token, tenant, locale }: { token: string; tenant: string; locale: string }) {
  const t = useMemo(() => screenStrings(locale), [locale]);
  const [page, setPage] = useState(0);
  const lists: Got<Page<OptionList>> = useLoaded(() => loadLists(token, tenant, page), [token, tenant], page);
  // the list chosen stays open while the reader looks at another page of them
  const [pick, setPick] = useState<OptionList>();
  useEffect(() => (setPick(undefined), setPage(0)), [token, tenant]);
  if (lists.state === 'loading' || lists.state === 'not-connected') return <p className="muted">{t('screens.loading')}</p>;
  if (lists.state === 'error') return <Failed message={lists.message} read={LISTS} t={t} />;
  const items = lists.data.items;
  const current = pick ?? items.find((l) => l.status === 'active') ?? items[0];
  return (
    <div className="screens lists">
      <header className="screens-head">
        <p className="muted">{t('lists.lead')}</p>
      </header>
      {!lists.data.can?.create && (
        <p className="card note" data-testid="lists-read-only">
          {t('lists.read_only')}
        </p>
      )}
      <div className="screens-body">
        <nav className="card screen-list" aria-label={t('lists.yours')}>
          {items.length === 0 && <p className="muted">{t('lists.none')}</p>}
          {items.map((l) => (
            <button key={l.id} type="button" aria-current={l.id === current?.id ? 'page' : undefined} onClick={() => setPick(l)}>
              <span className="name">
                {named(l, locale)}
                {l.status === 'archived' && <span className="mark">{t('lists.archived')}</span>}
              </span>
            </button>
          ))}
          <Pager t={t} name={t('lists.yours')} page={page} total={lists.data.total ?? 0} go={(n) => (setPick(current), setPage(n))} />
        </nav>
        {current && <Values key={current.id} list={current} token={token} tenant={tenant} locale={locale} t={t} />}
      </div>
    </div>
  );
}

/** A name in English and French; `make` answers a message when it is refused. A name needs a letter or a digit. */
function NameForm({ t, name, first, go, row, make }: { t: ST; name: string; first: string; go: string; row?: boolean; make: (en: string, fr: string) => Promise<string | undefined> }) {
  const [en, setEn] = useState('');
  const [fr, setFr] = useState('');
  const [error, setError] = useState('');
  // the name stays until accepted; a second press on the name being sent sends nothing (a value is never deleted)
  const sending = useRef('');
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!codeOf(en.trim())) return setError(t('lists.need_name'));
    const [a, b] = [en, fr];
    const key = JSON.stringify([a.trim(), b.trim()]);
    if (sending.current === key) return;
    sending.current = key;
    const refused = await make(a.trim(), b.trim());
    if (sending.current === key) sending.current = '';
    setError(refused ?? '');
    if (refused === undefined) (setEn((x) => (x === a ? '' : x)), setFr((x) => (x === b ? '' : x)));
  };
  return (
    <form className={row ? 'list-form row' : 'list-form'} onSubmit={submit} aria-label={name}>
      <label>
        {first}
        <input value={en} onChange={(e) => setEn(e.target.value)} />
      </label>
      <label>
        {t('lists.in_other')}
        <input value={fr} onChange={(e) => setFr(e.target.value)} lang={OTHER} />
      </label>
      <button type="submit" className="btn primary">
        {go}
      </button>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}

/** One write of a change: the value it goes to ('' for a new one) and the call, at that value as last answered. */
type Step = [string, (v: OptionValue) => Promise<Got<OptionValue>>];

function Values({ list, token, tenant, locale, t }: { list: OptionList; token: string; tenant: string; locale: string; t: ST }) {
  const [again, setAgain] = useState(0);
  const [page, setPage] = useState(0);
  const vals: Got<Page<OptionValue>> = useLoaded(() => loadValues(token, tenant, list.id, page), [token, tenant, list.id], `${again}.${page}`);
  const [error, setError] = useState('');
  // a refused change puts the rows back as the server holds them (`gen` renews what the inputs hold)
  const [gen, setGen] = useState(0);
  // Writes go one after the other, each at the version the one before it left (`latest`), then the list is read
  // again once none waits: a change made while another is being saved is never sent at an old version.
  const latest = useRef(new Map<string, OptionValue>());
  const queue = useRef<Promise<void>>(Promise.resolve());
  const waiting = useRef(0);
  useEffect(() => {
    if (vals.state !== 'ok') return;
    if (waiting.current === 0) latest.current = new Map();
    // another page read while a change is being saved: its values join, never an older answer over a newer one
    for (const v of vals.data.items) if ((latest.current.get(v.id)?.version ?? -1) <= v.version) latest.current.set(v.id, v);
  }, [vals]);
  // A change is planned in its turn, from the values as last answered; the first refusal stops the rest of it. A plan
  // over the `whole` list reads the values of its other pages first (the shown ones stay as last answered).
  const write = (plan: (now: OptionValue[]) => Step[], whole = false): Promise<boolean> => {
    // a new round of writes clears the last message; a later success in the same round keeps it
    if (waiting.current === 0) setError('');
    waiting.current += 1;
    let done = false;
    queue.current = queue.current.then(async () => {
      let r: Got<OptionValue> | Got<OptionValue[]> | undefined;
      if (whole) {
        r = await allValues(token, tenant, list.id);
        if (r.state === 'ok') latest.current = new Map(r.data.map((v) => [v.id, latest.current.get(v.id) ?? v]));
      }
      const now = [...latest.current.values()].sort((x, y) => x.sort_order - y.sort_order);
      for (const [id, send] of r?.state === 'error' ? [] : plan(now)) {
        const v = latest.current.get(id);
        if (id && !v) continue;
        const sent = (r = await send(v!));
        if (sent.state === 'ok') latest.current.set(sent.data.id, { ...v, ...sent.data });
        if (sent.state === 'error') break;
      }
      if (r?.state === 'error') {
        setError(t(r.message === 'record.stale' ? 'lists.stale' : 'lists.refused', { code: r.message }));
        setGen((g) => g + 1);
      }
      waiting.current -= 1;
      if (waiting.current === 0) setAgain((n) => n + 1);
      done = r?.state !== 'error';
    });
    return queue.current.then(() => done);
  };
  // A move across a page's edge and a new value (the last) are followed to their page, unless the reader went on to
  // another meanwhile. After a move the keyboard goes on from the row that moved, on the same arrow; after an add it
  // stays in the form, for the next one.
  const moved = useRef<{ code: string; by: -1 | 1 } | null>(null);
  const shown = useRef(page);
  shown.current = page;
  const follow = (move?: { code: string; by: -1 | 1 }) => {
    const now = [...latest.current.values()].sort((x, y) => x.sort_order - y.sort_order);
    const to = Math.floor(Math.max(0, move ? now.findIndex((v) => v.code === move.code) : now.length - 1) / PAGE_ROWS);
    if (to === page || shown.current !== page) return;
    moved.current = move ?? null;
    setPage(to);
  };
  useEffect(() => {
    const m = moved.current;
    const arrows = m ? [...document.querySelectorAll<HTMLButtonElement>(`tr[data-value="${m.code}"] .moves button`)] : [];
    if (!m || !arrows.length) return;
    (m.by > 0 ? arrows.reverse() : arrows).find((b) => !b.disabled)?.focus();
    moved.current = null;
  }, [vals]);
  const one = (id: string, send: Step[1]) => void write(() => [[id, send]]);
  if (vals.state === 'loading' || vals.state === 'not-connected') return <p className="muted">{t('screens.loading')}</p>;
  if (vals.state === 'error') return <Failed message={vals.message} read={VALUES} t={t} />;
  const rows = vals.data.items;
  const total = vals.data.total ?? rows.length;
  const archived = rows.filter((v) => v.status === 'archived');
  return (
    <section className="card values" aria-labelledby="list-title" data-list={list.code}>
      <h2 id="list-title">{named(list, locale)}</h2>
      {list.status === 'archived' && <p className="muted">{t('lists.list_archived')}</p>}
      <div className="table-wrap">
        <table className="values-table">
          <thead>
            <tr>
              <th scope="col">{t('lists.order')}</th>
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
                <td colSpan={4} className="muted">
                  {t('lists.no_values')}
                </td>
              </tr>
            )}
            {rows.map((v, i) => (
              <ValueRow
                key={`${v.id}.${gen}`}
                v={v}
                t={t}
                up={v.status === 'active' && (page > 0 || neighbour(rows, i, -1) >= 0)}
                down={v.status === 'active' && ((page + 1) * PAGE_ROWS < total || neighbour(rows, i, 1) >= 0)}
                move={(by) =>
                  write((now) => reorder(now, now.findIndex((x) => x.id === v.id), by).map(({ id, sort_order }): Step => [id, (x) => patchValue(token, tenant, x, { sort_order })]), true).then((saved) => saved && follow({ code: v.code, by }))
                }
                rename={(change) => one(v.id, (cur) => patchValue(token, tenant, cur, change))}
                command={(c) => one(v.id, (cur) => valueCommand(token, tenant, cur, c))}
              />
            ))}
          </tbody>
        </table>
      </div>
      <Pager t={t} name={named(list, locale)} page={page} total={total} go={setPage} />
      {archived.length > 0 && (
        <p className="card note" data-testid="archived-note">
          {t(archived.length === 1 ? 'lists.archived_note_one' : 'lists.archived_note', { names: archived.map((v) => `“${v.label}”`).join(', ') })}
        </p>
      )}
      {vals.data.can?.create && list.status === 'active' && (
        <NameForm
          t={t}
          row
          name={t('lists.add_value')}
          first={t('lists.new_value')}
          go={t('lists.add')}
          make={(label, other) =>
            write((now) => [
              // a code of its own, never changed after, and the place after the last value whatever their numbers
              ['', () => createValue(token, tenant, { list_id: list.id, code: freeCode(codeOf(label), now.map((r) => r.code)), label, ...(other ? { labels: { [OTHER]: other } } : {}), sort_order: Math.max(0, ...now.map((r) => r.sort_order)) + 10 })],
            ], true).then((accepted) => (accepted ? (follow(), undefined) : ''))
          }
        />
      )}
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      <p className="muted small">{t('lists.keeps_code')}</p>
      <SupportDetails names={[list.code, ...rows.map((v) => v.code)]} />
    </section>
  );
}

function ValueRow({ v, t, up, down, move, rename, command }: {
  v: OptionValue;
  t: ST;
  up: boolean;
  down: boolean;
  move: (by: -1 | 1) => void;
  rename: (change: Partial<Pick<OptionValue, 'label' | 'labels'>>) => void;
  command: (c: 'archive' | 'reactivate') => void;
}) {
  const edit = !!v._can?.edit && v.status === 'active';
  const fr = v.labels?.[OTHER] ?? '';
  const [en, setEn] = useState(v.label);
  const [other, setOther] = useState(fr);
  // `held`: each input's wording as last read or sent. A new read replaces an input only while it still holds that
  // wording (`was`: React may run the updater after `held` moved on); a commit compares with it, so an undo is sent.
  const held = useRef({ en: v.label, other: fr });
  useEffect(() => {
    const was = held.current.en;
    setEn((x) => (x === was ? v.label : x));
    held.current.en = v.label;
  }, [v.label]);
  useEffect(() => {
    const was = held.current.other;
    setOther((x) => (x === was ? fr : x));
    held.current.other = fr;
  }, [fr]);
  const commitEn = () => {
    const x = en.trim();
    if (!x) return setEn(held.current.en);
    if (x === held.current.en) return;
    held.current.en = x;
    rename({ label: x });
  };
  const commitOther = () => {
    const x = other.trim();
    if (x === held.current.other) return;
    held.current.other = x;
    const labels = { ...(v.labels ?? {}) };
    if (x) labels[OTHER] = x;
    else delete labels[OTHER];
    rename({ labels });
  };
  return (
    <tr className={v.status === 'archived' ? 'off' : undefined} data-value={v.code}>
      <td>
        <div className="moves">
          <button type="button" className="icon" aria-label={t('lists.up', { name: v.label })} disabled={!v._can?.edit || !up} onClick={() => move(-1)}>
            ↑
          </button>
          <button type="button" className="icon" aria-label={t('lists.down', { name: v.label })} disabled={!v._can?.edit || !down} onClick={() => move(1)}>
            ↓
          </button>
        </div>
      </td>
      <td>
        <input aria-label={t('lists.english_of', { name: v.label })} value={en} readOnly={!edit} onChange={(e) => setEn(e.target.value)} onBlur={commitEn} />
      </td>
      <td>
        <input aria-label={t('lists.other_of', { name: v.label })} lang={OTHER} value={other} placeholder={v.label} readOnly={!edit} onChange={(e) => setOther(e.target.value)} onBlur={commitOther} />
      </td>
      <td>
        {v.status === 'archived' ? (
          <>
            <span className="chip">{t('lists.archived')}</span>
            {v._can?.reactivate && (
              <button type="button" className="link" onClick={() => command('reactivate')}>
                {t('lists.bring_back')}
              </button>
            )}
          </>
        ) : (
          v._can?.archive && (
            <button type="button" className="link" onClick={() => command('archive')}>
              {t('lists.archive')}
            </button>
          )
        )}
      </td>
    </tr>
  );
}
