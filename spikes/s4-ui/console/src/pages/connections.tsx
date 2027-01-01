import { useEffect, useRef, useState } from 'react';
import { call, why } from '../draft';
import type { Key, T } from '../i18n';
import { FIXTURES, type Loaded } from '../source';
import { confirmsOf, offerOf, ProviderForm, unconfirmed, words, type Asks } from './connection-form';
import type { MessagesConfig } from './messages';
import { refused, Resourced, SupportName } from './state';

/** One kind of `GET /v1/settings/connections` (crates/server/src/settings_connections.rs, ADR 037). */
// label: the kind's name in the pack's words; recipients: it sends to people (while testing, only to the agency's
// test recipients); providers: the ids on offer; provider null: none chosen yet.
export type Connection = {
  kind: string; label: string; recipients: boolean; providers: string[]; provider: string | null;
  state: 'off' | 'testing' | 'on' | 'failing' | null; version: number | null; settings: Record<string, unknown>;
  last_failure: string | null; last_failure_words?: Record<string, string> | null; changed_by: string | null; changed_at: string | null;
} & Pick<Asks, 'offers' | 'confirm' | 'templates'>;
/** One declared key of `GET /v1/settings/secrets` (settings_secrets.rs): whether it is set, never its value. */
export type Secret = { name: string; label: string; set: boolean; version: number | null; set_by: string | null; set_at: string | null };
export type Connections = { items: Connection[] };
/** `GET /v1/settings/connections/{kind}/deliveries` (kernel connections/log.rs): the newest messages of a kind that sends
 *  to people, never their recipient or text; `more`: older ones exist. */
export type Delivery = {
  id: string; entity: string; record_id: string; template: string; state: string; attempts: number;
  reason: { code: string; params: Record<string, unknown> } | null; created_at: string | null; sent_at: string | null;
};
export type Deliveries = { items: Delivery[]; more: boolean };
const SENT: Record<string, Key> = {
  pending: 'connections.sent.pending', sending: 'connections.sent.sending', unknown: 'connections.sent.unknown', checking: 'connections.sent.checking',
  sent: 'connections.sent.sent', refused: 'connections.sent.refused', dead: 'connections.sent.dead',
};
// the fixtures build reads its sample log; the product build asks the server
const sample = FIXTURES ? import.meta.glob('../../fixtures/settings-deliveries.json', { import: 'default' }) : {};
export type Secrets = { items: Secret[] };

const STATE: Record<string, Key> = { off: 'connections.state.off', testing: 'connections.state.testing', on: 'connections.state.on', failing: 'connections.state.failing' };
/** The refusals this page can meet, in words; any other shows its code. */
const REFUSAL: Record<string, Key> = {
  'connection.missing_setting': 'connections.refused.missing_setting', 'secrets.not_configured': 'connections.refused.not_configured', 'secrets.too_long': 'connections.refused.too_long',
  'connection.bad_setting': 'connections.refused.bad_setting', 'connection.private_host': 'connections.refused.private_host', 'connection.not_confirmed': 'connections.refused.not_confirmed',
  'connection.no_test': 'connections.refused.no_test', 'connection.switched_off': 'connections.refused.switched_off', 'connection.changed': 'connections.refused.changed',
  'connection.missing_secret': 'connections.refused.missing_secret', 'connection.no_test_recipient': 'connections.refused.no_test_recipient',
  'messaging.live_outside_production': 'connections.refused.live_outside_production',
};
const said = (w: ReturnType<typeof why>, t: T) => (w.code && REFUSAL[w.code] ? t(REFUSAL[w.code]) : refused(w, t));

type Failed = { code: string; texts: Record<string, string> };
/** What went wrong, in the pack's words, which say what to correct; the code is for support. */
function Failure({ of: f, t, locale }: { of: Failed; t: T; locale: string }) {
  const said = words(f.texts, locale, '');
  return <>{said && <span data-failure>{said}</span>} <SupportName name={f.code} t={t} /></>;
}

/** The agency's connections and their keys: a provider per kind from those on offer; a key typed once, sent, never
 * shown again. The server decides who may change either, and the state each change leaves. */
export function ConnectionsPage({ v, keys, texts, t, locale, token, tenant, changed }: {
  v: Loaded<Connections>; keys: Loaded<Secrets>; t: T; locale: string; token?: string; tenant: string;
  texts?: Loaded<MessagesConfig>; // the messages' names, for the log (their keys while it is not read)
  changed: () => void; // read both lists again
}) {
  const [pick, setPick] = useState<Record<string, string>>({});
  const [editing, setEditing] = useState(''); // the kind whose provider's settings are open
  const [typed, setTyped] = useState<Record<string, string>>({});
  // why the next change is made: sent with it as `reason` and kept in the activity log, then emptied, so it never goes
  // with a later change it was not written for
  const [note, setNote] = useState('');
  const reason = note.trim();
  const withReason = <T extends object>(b: T) => (reason ? { ...b, reason } : b);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState<{ at: string; text: string } | null>(null);
  const [local, setLocal] = useState<{ c: Record<string, Partial<Connection>>; k: Record<string, boolean> }>({ c: {}, k: {} }); // the fixtures build changes the shown rows only
  const [tested, setTested] = useState<Record<string, Failed | null>>({}); // per kind: null passed, else the failure
  const [log, setLog] = useState<{ kind: string; v: Loaded<Deliveries> } | null>(null);
  const gone = useRef(false); // remounted per agency (key={tenant}): an answer after this page is gone changes nothing
  useEffect(() => ((gone.current = false), () => void (gone.current = true)), []);
  const date = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeZone: 'UTC' });
  // `says`: this change sends the reason (a connection's PUT, a key's PUT or DELETE). Only such a change empties it, and
  // only if it is still the words it sent: a test or a cleared failure sends none, words typed meanwhile wait for the next
  const send = async (at: string, go: () => Promise<unknown>, fixture: () => void, says = false) => {
    if (busy) return;
    setBusy(at);
    setError(null);
    setTested({}); // a test answer stands only until the next change or test: never beside what it did not test
    try {
      if (FIXTURES) fixture();
      else if ((await go(), !gone.current)) changed();
      if (says && !gone.current) setNote((n) => (n === note ? '' : n));
      return true;
    } catch (e) {
      if (!gone.current) setError({ at, text: said(why(e), t) });
      return false;
    } finally {
      if (!gone.current) setBusy('');
    }
  };
  const put = (c: Connection, body: { provider: string; settings: Record<string, unknown>; off?: boolean }, after: Partial<Connection>) =>
    send(c.kind, () => call('PUT', `/v1/settings/connections/${encodeURIComponent(c.kind)}`, token, tenant, withReason(body)), () => setLocal((l) => ({ ...l, c: { ...l.c, [c.kind]: after } })), true);
  const kindPath = (c: Connection, then: string) => `/v1/settings/connections/${encodeURIComponent(c.kind)}/${then}`;
  const test = (c: Connection) => send(`${c.kind}`, async () => {
    const r = (await call('POST', kindPath(c, 'test'), token, tenant, {})) as { failure: string | null; failure_words?: Record<string, string> | null };
    if (!gone.current) setTested((x) => ({ ...x, [c.kind]: r.failure === null ? null : { code: r.failure, texts: r.failure_words ?? {} } }));
  }, () => (setTested((x) => ({ ...x, [c.kind]: null })), setLocal((l) => ({ ...l, c: { ...l.c, [c.kind]: { ...l.c[c.kind], state: 'on', last_failure: null } } }))));
  const clear = (c: Connection) => send(c.kind, () => call('POST', kindPath(c, 'clear-failure'), token, tenant, {}),
    () => setLocal((l) => ({ ...l, c: { ...l.c, [c.kind]: { ...l.c[c.kind], last_failure: null } } })));
  const showLog = async (c: Connection) => {
    setLog({ kind: c.kind, v: { state: 'loading' } });
    let v: Loaded<Deliveries>;
    try {
      const file = Object.values(sample)[0];
      v = { state: 'ok', data: (FIXTURES && file ? await file() : await call('GET', kindPath(c, 'deliveries'), token, tenant)) as Deliveries };
    } catch (e) {
      v = why(e);
    }
    if (!gone.current) setLog((l) => (l?.kind === c.kind ? { kind: c.kind, v } : l)); // only the kind still asked for
  };
  const name = (template: string) => (texts?.state === 'ok' && texts.data.templates.find((x) => x.key === template)?.label) || template;
  const keyName = (key: string) => (keys.state === 'ok' && keys.data.items.find((s) => s.name === key)?.label) || key;
  const when = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: 'UTC' });
  const alert = (at: string) => error?.at === at && <p className="error" role="alert">{error.text}</p>;
  return (
    <Resourced v={v} t={t}>
      {(d) => {
        // one form at a time, on a card of its own: in the table a phone would cut the words an admin says yes to
        const forms = d.items.map((x) => ({ ...x, ...local.c[x.kind] })).filter((c) => pick[c.kind] || (editing === c.kind && c.provider));
        return (
        <div className="connections">
          <section className="card" data-section="reason">
            <label className="field">
              {t('connections.reason')}
              <input type="text" value={note} onChange={(e) => setNote(e.target.value)} />
            </label>
            <p className="muted">{t('connections.reason_note')}</p>
          </section>
          <section className="card" data-section="connections">
            <h2>{t('connections.title')}</h2>
            <div className="table-box">
              <table>
                <thead>
                  <tr>{(['kind', 'provider', 'state', 'change'] as const).map((col) => <th key={col} scope="col">{t(`connections.col.${col}`)}</th>)}</tr>
                </thead>
                <tbody>
                  {d.items.map((listed) => {
                    const c = { ...listed, ...local.c[listed.kind] };
                    const chosen = pick[c.kind] ?? '';
                    return (
                      <tr key={c.kind} data-kind={c.kind}>
                        <th scope="row">{c.label}</th>
                        <td>{c.provider ?? <span className="muted">{t('connections.none')}</span>}</td>
                        <td>
                          {c.state ? <span className={`chip state-${c.state}`}>{t(STATE[c.state])}</span> : '—'}
                          {c.state === 'testing' && <p className="muted">{t(c.recipients ? 'connections.testing_recipients' : 'connections.testing_check')}</p>}
                          {c.last_failure && <Failure of={{ code: c.last_failure, texts: c.last_failure_words ?? {} }} t={t} locale={locale} />}
                          {c.changed_at && <p className="muted">{t('connections.changed', { at: date.format(new Date(c.changed_at)) })}</p>}
                          {c.kind in tested && (tested[c.kind] === null
                            ? <p className="ok" role="status" data-tested="passed">{t('connections.test_passed')}</p>
                            : <p className="error" role="status" data-tested="failed">{t('connections.test_failed')} <Failure of={tested[c.kind]!} t={t} locale={locale} /></p>)}
                          {c.provider && c.state !== 'off' && <button type="button" disabled={!!busy} onClick={() => test(c)}>{t('connections.test')}</button>}{' '}
                          {c.last_failure && <button type="button" disabled={!!busy} onClick={() => clear(c)}>{t('connections.clear')}</button>}{' '}
                          {c.recipients && c.provider && <button type="button" aria-expanded={log?.kind === c.kind} onClick={() => (log?.kind === c.kind ? setLog(null) : showLog(c))}>{t('connections.log_show')}</button>}
                        </td>
                        <td>
                          {c.providers.length === 0 ? (
                            <span className="muted">{t('connections.no_offer')}</span>
                          ) : (
                            <>
                              <label className="field inline">
                                {t('connections.choose')}
                                <select value={chosen} onChange={(e) => (setPick({ [c.kind]: e.target.value }), setEditing(''))}>
                                  <option value="">—</option>
                                  {c.providers.filter((p) => p !== c.provider).map((p) => <option key={p} value={p}>{p}</option>)}
                                </select>
                              </label>
                              {unconfirmed(c) && <p className="muted" data-unconfirmed>{t('connections.unconfirmed')}</p>}
                              {c.provider && !chosen && (offerOf(c, c.provider)?.settings.length || confirmsOf(c, c.provider).length || c.templates?.some((x) => x.provider === c.provider)) ? (
                                <button type="button" aria-expanded={editing === c.kind} onClick={() => (setPick({ ...pick, [c.kind]: '' }), setEditing(editing === c.kind ? '' : c.kind))}>{t('connections.settings')}</button>
                              ) : null}{' '}
                              {c.provider && <button type="button" disabled={!!busy || (c.state === 'off' && unconfirmed(c))} onClick={() => put(c, { provider: c.provider!, settings: c.settings, off: c.state !== 'off' }, { state: c.state === 'off' ? 'testing' : 'off' })}>
                                {t(c.state === 'off' ? 'connections.turn_on' : 'connections.turn_off')}</button>}
                            </>
                          )}
                          {!chosen && editing !== c.kind && alert(c.kind)}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          </section>
          {forms.map((c) => {
            const chosen = pick[c.kind];
            const provider = chosen || c.provider!;
            return (
              <section key={`${c.kind} ${provider} ${c.version}`} className="card" data-section="provider-form" aria-label={t('connections.form_title', { kind: c.label, provider })}>
                <h2>{t('connections.form_title', { kind: c.label, provider })}</h2>
                {chosen && c.provider && <p>{t('connections.keys_dropped', { provider: c.provider })}</p>}
                <ProviderForm c={c} provider={provider} action={t(chosen ? 'connections.use' : 'connections.settings_save')} busy={!!busy} t={t} locale={locale} message={name} keyName={keyName}
                  send={async (settings) => {
                    if (await put(c, { provider, settings }, chosen ? { provider, state: 'testing', settings } : { settings })) (setPick({}), setEditing(''));
                  }} />
                {alert(c.kind)}
              </section>
            );
          })}
          {log && (
            <section className="card" data-section="deliveries" aria-label={t('connections.log_title', { kind: d.items.find((x) => x.kind === log.kind)?.label ?? log.kind })}>
              <h2>{t('connections.log_title', { kind: d.items.find((x) => x.kind === log.kind)?.label ?? log.kind })}</h2>
              <p className="muted">{t('connections.log_note')}</p>
              <Resourced v={log.v} t={t}>
                {(g) => g.items.length === 0 ? <p className="muted">{t(g.more ? 'connections.log_none_seen' : 'connections.log_none')}</p> : (
                  <div className="table-box">
                    <table>
                      <thead><tr>{(['message', 'state', 'at'] as const).map((col) => <th key={col} scope="col">{t(`connections.log_col.${col}`)}</th>)}</tr></thead>
                      <tbody>
                        {g.items.map((m) => (
                          <tr key={m.id} data-state={m.state}>
                            <td>{name(m.template)}</td>
                            <td>
                              {SENT[m.state] ? t(SENT[m.state]) : m.state}
                              {m.attempts > 1 && <span className="muted"> {t('connections.log_attempts', { n: m.attempts })}</span>}
                              {m.reason && <SupportName name={m.reason.code} t={t} />}
                            </td>
                            <td>{t('activity.at', { at: when.format(new Date(m.sent_at ?? m.created_at ?? '')) })}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                    {g.more && <p className="muted">{t('connections.log_more', { n: g.items.length })}</p>}
                  </div>
                )}
              </Resourced>
            </section>
          )}
          <section className="card" data-section="keys">
            <h2>{t('connections.keys')}</h2>
            <p className="muted">{t('connections.keys_note')}</p>
            <Resourced v={keys} t={t}>
              {(k) => (
                <ul className="keys">
                  {k.items.map((s) => {
                    const set = local.k[s.name] ?? s.set;
                    const at = `key:${s.name}`;
                    return (
                      <li key={s.name} data-key={s.name}>
                        <strong>{s.label}</strong> <SupportName name={s.name} t={t} />
                        <span className={`chip ${set ? 'state-on' : 'state-off'}`}>{set ? (s.set_at && !FIXTURES ? t('connections.key_set_at', { at: date.format(new Date(s.set_at)) }) : t('connections.key_set')) : t('connections.key_unset')}</span>
                        <label className="field">
                          {t(set ? 'connections.key_replace' : 'connections.key_enter')}
                          <input type="password" autoComplete="off" value={typed[s.name] ?? ''} onChange={(e) => setTyped({ ...typed, [s.name]: e.target.value })} />
                        </label>
                        <button type="button" disabled={!typed[s.name] || !!busy} onClick={async () => {
                          const value = typed[s.name];
                          setTyped({ ...typed, [s.name]: '' }); // emptied at once: the key is never on the page after it is sent
                          await send(at, () => call('PUT', `/v1/settings/secrets/${encodeURIComponent(s.name)}`, token, tenant, withReason({ value })), () => setLocal((l) => ({ ...l, k: { ...l.k, [s.name]: true } })), true);
                        }}>{t('connections.key_save')}</button>{' '}
                        {set && <button type="button" disabled={!!busy} onClick={() => send(at, () => call('DELETE', `/v1/settings/secrets/${encodeURIComponent(s.name)}`, token, tenant, reason ? { reason } : undefined), () => setLocal((l) => ({ ...l, k: { ...l.k, [s.name]: false } })), true)}>
                          {t('connections.key_remove')}</button>}
                        {alert(at)}
                      </li>
                    );
                  })}
                </ul>
              )}
            </Resourced>
          </section>
        </div>
        );
      }}
    </Resourced>
  );
}
