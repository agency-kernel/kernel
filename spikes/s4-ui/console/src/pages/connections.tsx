import { useEffect, useRef, useState } from 'react';
import { call, why } from '../draft';
import type { Key, T } from '../i18n';
import { FIXTURES, type Loaded } from '../source';
import { refused, Resourced, SupportName } from './state';

/** One kind of `GET /v1/settings/connections` (crates/server/src/settings_connections.rs, ADR 037). */
// label: the kind's name in the pack's words; recipients: it sends to people (while testing, only to the agency's
// test recipients); providers: the ids on offer; provider null: none chosen yet.
export type Connection = {
  kind: string; label: string; recipients: boolean; providers: string[]; provider: string | null;
  state: 'off' | 'testing' | 'on' | 'failing' | null; version: number | null; settings: Record<string, unknown>;
  last_failure: string | null; changed_by: string | null; changed_at: string | null;
};
/** One declared key of `GET /v1/settings/secrets` (settings_secrets.rs): whether it is set, never its value. */
export type Secret = { name: string; label: string; set: boolean; version: number | null; set_by: string | null; set_at: string | null };
export type Connections = { items: Connection[] };
export type Secrets = { items: Secret[] };

const STATE: Record<string, Key> = { off: 'connections.state.off', testing: 'connections.state.testing', on: 'connections.state.on', failing: 'connections.state.failing' };
/** The refusals this page can meet, in words; any other shows its code. */
const REFUSAL: Record<string, Key> = { 'connection.missing_setting': 'connections.refused.missing_setting', 'secrets.not_configured': 'connections.refused.not_configured', 'secrets.too_long': 'connections.refused.too_long' };
const said = (w: ReturnType<typeof why>, t: T) => (w.code && REFUSAL[w.code] ? t(REFUSAL[w.code]) : refused(w, t));

/** The agency's connections and their keys: a provider per kind from those on offer; a key typed once, sent, never
 * shown again. The server decides who may change either, and the state each change leaves. */
export function ConnectionsPage({ v, keys, t, locale, token, tenant, changed }: {
  v: Loaded<Connections>; keys: Loaded<Secrets>; t: T; locale: string; token?: string; tenant: string;
  changed: () => void; // read both lists again
}) {
  const [pick, setPick] = useState<Record<string, string>>({});
  const [typed, setTyped] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState('');
  const [error, setError] = useState<{ at: string; text: string } | null>(null);
  const [local, setLocal] = useState<{ c: Record<string, Partial<Connection>>; k: Record<string, boolean> }>({ c: {}, k: {} }); // the fixtures build changes the shown rows only
  const gone = useRef(false); // remounted per agency (key={tenant}): an answer after this page is gone changes nothing
  useEffect(() => ((gone.current = false), () => void (gone.current = true)), []);
  const date = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeZone: 'UTC' });
  const send = async (at: string, go: () => Promise<unknown>, fixture: () => void) => {
    if (busy) return;
    setBusy(at);
    setError(null);
    try {
      if (FIXTURES) fixture();
      else if ((await go(), !gone.current)) changed();
      return true;
    } catch (e) {
      if (!gone.current) setError({ at, text: said(why(e), t) });
      return false;
    } finally {
      if (!gone.current) setBusy('');
    }
  };
  const put = (c: Connection, body: { provider: string; settings: Record<string, unknown>; off?: boolean }, after: Partial<Connection>) =>
    send(c.kind, () => call('PUT', `/v1/settings/connections/${encodeURIComponent(c.kind)}`, token, tenant, body), () => setLocal((l) => ({ ...l, c: { ...l.c, [c.kind]: after } })));
  const alert = (at: string) => error?.at === at && <p className="error" role="alert">{error.text}</p>;
  return (
    <Resourced v={v} t={t}>
      {(d) => (
        <div className="connections">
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
                          {c.last_failure && <SupportName name={c.last_failure} t={t} />}
                          {c.changed_at && <p className="muted">{t('connections.changed', { at: date.format(new Date(c.changed_at)) })}</p>}
                        </td>
                        <td>
                          {c.providers.length === 0 ? (
                            <span className="muted">{t('connections.no_offer')}</span>
                          ) : (
                            <>
                              <label className="field inline">
                                {t('connections.choose')}
                                <select value={chosen} onChange={(e) => setPick({ ...pick, [c.kind]: e.target.value })}>
                                  <option value="">—</option>
                                  {c.providers.filter((p) => p !== c.provider).map((p) => <option key={p} value={p}>{p}</option>)}
                                </select>
                              </label>
                              {chosen && c.provider && <p className="muted">{t('connections.keys_dropped', { provider: c.provider })}</p>}
                              <button type="button" disabled={!chosen || !!busy} onClick={async () => {
                                if (await put(c, { provider: chosen, settings: {} }, { provider: chosen, state: 'testing', settings: {} })) setPick({ ...pick, [c.kind]: '' });
                              }}>{t('connections.use')}</button>{' '}
                              {c.provider && <button type="button" disabled={!!busy} onClick={() => put(c, { provider: c.provider!, settings: c.settings, off: c.state !== 'off' }, { state: c.state === 'off' ? 'testing' : 'off' })}>
                                {t(c.state === 'off' ? 'connections.turn_on' : 'connections.turn_off')}</button>}
                            </>
                          )}
                          {alert(c.kind)}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          </section>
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
                          await send(at, () => call('PUT', `/v1/settings/secrets/${encodeURIComponent(s.name)}`, token, tenant, { value }), () => setLocal((l) => ({ ...l, k: { ...l.k, [s.name]: true } })));
                        }}>{t('connections.key_save')}</button>{' '}
                        {set && <button type="button" disabled={!!busy} onClick={() => send(at, () => call('DELETE', `/v1/settings/secrets/${encodeURIComponent(s.name)}`, token, tenant), () => setLocal((l) => ({ ...l, k: { ...l.k, [s.name]: false } })))}>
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
      )}
    </Resourced>
  );
}
