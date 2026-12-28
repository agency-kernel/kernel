import { useEffect, useRef, useState } from 'react';
import type { Key, T } from '../i18n';
import type { Loaded } from '../source';
import { failed, NotConnected, Resourced, SupportName } from './state';

/** Labels of a role, record type and action in the reader's language; `null` where no text words the name. */
export type Labels = { role: string | null; entity: string | null; action: string | null };
/** One rule of `GET /v1/settings/access` (crates/server/src/settings_access.rs): the kernel's decision, worded. */
/** One clause of a rule: `other` is a rule the kernel gives as its text, which nothing words. */
export type Clause = { kind: string; text?: string };
export type AccessItem = {
  role: string;
  entity: string;
  action: string;
  decision: 'always' | 'never' | 'when';
  when: Clause[][];
  unless: Clause[][];
  sentence: string;
  labels: Labels;
};
type Named = Record<string, string | null>;
export type AccessMap = {
  roles: string[];
  entities: string[];
  actions: string[];
  items: AccessItem[];
  labels: { roles: Named; entities: Named; actions: Named };
  unlabelled: string[];
};
/** Asks one rule; `locale` is the language the answer is worded in. */
export type Check = ((role: string, entity: string, action: string) => Promise<Loaded<AccessItem>>) & { locale: string };

const TABS = ['roles', 'people'] as const;
type Tab = (typeof TABS)[number];
const TAB: Record<Tab, Key> = { roles: 'roles.tab.roles', people: 'roles.tab.people' };
// the people of the agency and their roles: no endpoint yet
const PEOPLE_ENDPOINT = 'GET /v1/config/access';

/** A name by its label; one the server gives no words for is shown as it is, never guessed (k-access-labels). */
const say = (labels: Named, n: string) => labels[n] ?? n;
const Name = ({ labels, n }: { labels: Named; n: string }) =>
  labels[n] ? <>{labels[n]}</> : <code className="key" data-unlabelled>{n}</code>;

/** A rule's text as the sentence quotes it: the kernel's `{now}` is the server's word for now there. */
const quoted = (text: string) => new RegExp(text.split('{now}').map((x) => x.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('.+?'));

/**
 * The server's sentence, with each rule it quotes as the kernel's text (`other` clauses) said in plain words; the
 * rule's text itself waits under Details for support.
 */
function Sentence({ x, t }: { x: AccessItem; t: T }) {
  const raw = [...x.when, ...x.unless].flat().filter((c) => c.kind === 'other' && c.text).map((c) => c.text!);
  if (!raw.length) return <>{x.sentence}</>;
  let said = x.sentence;
  for (const r of raw) said = said.replace(quoted(r), '\u0000');
  const parts = said.split('\u0000');
  return (
    <>
      {parts.map((p, i) => (
        <span key={i}>
          {p}
          {i < parts.length - 1 && <i data-raw-rule>{t('roles.raw_rule')}</i>}
        </span>
      ))}
      <SupportName name={raw.join(' ; ')} t={t} />
    </>
  );
}

/**
 * People & access, read only: what each role may do, as the kernel decides it from the live policies, and one check.
 * The people of the agency have no endpoint yet. Nothing here grants or changes anything.
 */
export function RolesPage({ v, t, check }: { v: Loaded<AccessMap>; t: T; check: Check }) {
  const [tab, setTab] = useState<Tab>('roles');
  return (
    <div className="roles-page">
      <div className="pills tabs-row" role="group" aria-label={t('roles.sections')}>
        {TABS.map((x) => (
          <button key={x} type="button" aria-pressed={x === tab} onClick={() => setTab(x)}>
            {t(TAB[x])}
          </button>
        ))}
      </div>
      {tab === 'roles' ? (
        <Resourced v={v} t={t}>
          {(d) => (
            <>
              <Roles d={d} t={t} />
              <CheckCard d={d} t={t} check={check} />
            </>
          )}
        </Resourced>
      ) : (
        <NotConnected t={t} endpoint={PEOPLE_ENDPOINT} />
      )}
    </div>
  );
}

function Roles({ d, t }: { d: AccessMap; t: T }) {
  const [role, setRole] = useState(d.roles[0] ?? '');
  const { roles, entities, actions } = d.labels;
  const can = d.items.filter((x) => x.role === role && x.decision !== 'never');
  const none = d.entities.filter((e) => !can.some((x) => x.entity === e));
  return (
    <div className="access-roles">
      <div role="group" aria-label={t('roles.role')} className="role-list">
        {d.roles.map((r) => (
          <button key={r} type="button" className="btn quiet" aria-pressed={r === role} onClick={() => setRole(r)}>
            <span><Name labels={roles} n={r} /></span>
            <span className="muted">{d.items.filter((x) => x.role === r && x.decision !== 'never').length}</span>
          </button>
        ))}
      </div>
      <section className="card" data-section="role" data-role={role}>
        <h2>
          <Name labels={roles} n={role} />
        </h2>
        <h3>{t('roles.can')}</h3>
        {can.length ? (
          <ul>
            {can.map((x) => (
              <li key={`${x.entity}.${x.action}`} data-rule={`${x.entity}.${x.action}`}>
                <b>
                  <Name labels={entities} n={x.entity} /> · <Name labels={actions} n={x.action} />
                </b>
                : <Sentence x={x} t={t} />
              </li>
            ))}
          </ul>
        ) : (
          <p>{t('roles.can_nothing')}</p>
        )}
        <h3>{t('roles.cannot')}</h3>
        <p data-cannot>
          {none.length
            ? none.map((e, i) => (
                <span key={e}>
                  {i ? ', ' : ''}
                  <Name labels={entities} n={e} />
                </span>
              ))
            : t('roles.cannot_none')}
        </p>
        <p className="muted">{t('roles.fixed')}</p>
        <SupportName name={role} t={t} />
      </section>
    </div>
  );
}

// a rule that holds on some records only says so; its sentence gives the cases
const ANSWER: Record<AccessItem['decision'], Key> = { always: 'roles.check.yes', when: 'roles.check.when', never: 'roles.check.no' };

function CheckCard({ d, t, check }: { d: AccessMap; t: T; check: Check }) {
  const [q, setQ] = useState({ role: d.roles[0] ?? '', entity: d.entities[0] ?? '', action: d.actions[0] ?? '' });
  const [a, setA] = useState<Loaded<AccessItem> | null>(null);
  // a later question, or a change of the picks, drops an earlier answer still on its way
  const asked = useRef(0);
  // an answer is worded in the language it was asked in: a change of language drops it, and one still on its way
  useEffect(() => {
    asked.current++;
    setA(null);
  }, [check.locale]);
  const pick = (k: keyof typeof q, list: string[], labels: Named, label: Key) => (
    <label>
      {t(label)}
      <select value={q[k]} onChange={(e) => (asked.current++, setQ({ ...q, [k]: e.target.value }), setA(null))}>
        {list.map((x) => (
          <option key={x} value={x}>
            {say(labels, x)}
          </option>
        ))}
      </select>
    </label>
  );
  return (
    <section className="card" data-section="check">
      <h2>{t('roles.check.title')}</h2>
      <div className="check-row">
        {pick('role', d.roles, d.labels.roles, 'roles.role')}
        {pick('entity', d.entities, d.labels.entities, 'roles.entity')}
        {pick('action', d.actions, d.labels.actions, 'roles.action')}
        <button
          type="button"
          className="btn primary"
          onClick={async () => {
            const n = ++asked.current;
            setA({ state: 'loading' });
            const got = await check(q.role, q.entity, q.action);
            if (n === asked.current) setA(got);
          }}
        >
          {t('roles.check.ask')}
        </button>
      </div>
      {a?.state === 'loading' && <p className="muted" role="status">{t('state.loading')}</p>}
      {/* the page is loaded: a refusal other than the role's or the sign-in's is about this check, never the page */}
      {a?.state === 'error' && <p className="error" role="alert">{a.status === 403 || a.status === 401 ? failed(a, t) : t('roles.check.failed', { code: a.code ?? a.message })}</p>}
      {a?.state === 'ok' && (
        <p data-answer={a.data.decision === 'never' ? 'no' : 'yes'}>
          <b>{t(ANSWER[a.data.decision])}</b> <Sentence x={a.data} t={t} />
        </p>
      )}
    </section>
  );
}
