import { useRef, useState } from 'react';
import { call, why } from '../draft';
import type { Key, T } from '../i18n';
import { FIXTURES, type Loaded } from '../source';
import type { OperatorList } from './support';
import type { TenantList } from './tenants';
import { refused, Resourced } from './state';
import { DiagnosticsPanel } from './support-diagnostics';

/** One grant of `GET /v1/platform/support` (crates/server/src/platform/support.rs, ADR 029 item 3). */
export type Grant = {
  id: string; tenant: string; state: string; reason: string; minutes: number; needs_second: boolean;
  requested_by: string; requested_email: string; requested_at: string; lapses_at: string; approved_by: string | null;
  approved_email: string | null; starts_at: string | null; ends_at: string | null; ended_at: string | null; ended_by: string | null;
  ended_by_operator: boolean | null;
};
export type Grants = { items: Grant[] };

const STATE: Record<string, Key> = { waiting: 'access.state.waiting', live: 'access.state.live', over: 'access.state.over', lapsed: 'access.state.lapsed', revoked: 'access.state.revoked' };
const REFUSAL: Record<string, Key> = {
  'platform.own_request': 'access.refused.own_request', 'platform.grant_not_waiting': 'access.refused.not_waiting',
  'platform.no_support_role': 'access.refused.no_support_role', 'platform.no_grant': 'access.refused.no_grant', 'field.above_max': 'access.refused.above_max', 'field.below_min': 'access.refused.below_min',
};
type Act = { id: string; what: 'countersign' | 'end' };

/**
 * Support access: an operator asks for a while in one agency's records, with a reason; a long one waits for a second
 * operator; either ends one. Support and platform admins act, read-only operators see the list; the server decides.
 */
export function AccessTab({ v, t, locale, token, agencies, team, changed }: { v: Loaded<Grants>; t: T; locale: string; token?: string; agencies: Loaded<TenantList>; team: Loaded<OperatorList>; changed: () => void }) {
  const me = team.state === 'ok' ? team.data.items.find((o) => o.you) : undefined;
  const acts = !!me && (me.role === 'platform_admin' || me.role === 'support');
  const list = agencies.state === 'ok' ? agencies.data.items : [];
  const [ask, setAsk] = useState({ tenant: '', minutes: '30', reason: '' });
  const [act, setAct] = useState<Act | null>(null);
  const [reason, setReason] = useState('');
  const [error, setError] = useState<{ at: string; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [reading, setReading] = useState<string | null>(null); // the grant whose agency's diagnostics are open
  const [local, setLocal] = useState<Grant[] | null>(null); // the fixtures build changes the shown rows only
  const sending = useRef(false);
  const at = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: 'UTC' });
  const when = (s: string | null) => (s ? t('activity.at', { at: at.format(new Date(s)) }) : '—'); // grants last minutes: say the clock
  const send = async (where: string, go: () => Promise<unknown>, fixture: () => void) => {
    if (sending.current) return;
    sending.current = true;
    setBusy(true);
    setError(null);
    try {
      if (FIXTURES) fixture();
      else (await go(), changed());
      return true;
    } catch (e) {
      const w = why(e);
      if (w.code === 'platform.grant_not_waiting' || w.code === 'platform.no_grant') changed(); // the list is out of date: read it again
      setError({ at: where, text: w.code && REFUSAL[w.code] ? t(REFUSAL[w.code], { max: String((e as { params?: { max?: number } }).params?.max ?? '') }) : refused(w, t) });
      return false;
    } finally {
      sending.current = false;
      setBusy(false);
    }
  };
  const minutes = /^\d+$/.test(ask.minutes.trim()) ? Number(ask.minutes) : NaN;
  const ready = !!ask.tenant && minutes > 0 && !!ask.reason.trim();
  const alert = (where: string) => error?.at === where && <p className="error" role="alert">{error.text}</p>;
  return (
    <Resourced v={v} t={t}>
      {(listed) => {
        const items = local ?? listed.items;
        const name = (id: string) => list.find((a) => a.id === id)?.name ?? id;
        const change = (g: Grant, to: Partial<Grant>) => setLocal(items.map((x) => (x.id === g.id ? { ...x, ...to } : x)));
        return (
          <section className="card" data-section="support-access">
            <h2>{t('access.title')}</h2>
            <p className="muted">{t('access.note')}</p>
            {acts && (
              <form className="access-ask" onSubmit={async (e) => {
                e.preventDefault();
                if (!ready) return;
                const body = { minutes, reason: ask.reason.trim() };
                const ok = await send('ask', () => call('POST', `/v1/platform/tenants/${encodeURIComponent(ask.tenant)}/support`, token, '', body), () =>
                  setLocal([{ id: `local-${items.length}`, tenant: ask.tenant, state: 'waiting', reason: body.reason, minutes, needs_second: true, requested_by: me!.id, requested_email: me!.email, requested_at: new Date().toISOString(), lapses_at: new Date(Date.now() + 3600e3).toISOString(), approved_by: null, approved_email: null, starts_at: null, ends_at: null, ended_at: null, ended_by: null, ended_by_operator: null }, ...items]));
                if (ok) setAsk({ tenant: '', minutes: '30', reason: '' });
              }}>
                <h3>{t('access.ask')}</h3>
                <label className="field">{t('access.agency')}
                  <select value={ask.tenant} onChange={(e) => setAsk({ ...ask, tenant: e.target.value })}>
                    <option value="">—</option>
                    {list.filter((a) => !a.suspended).map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
                  </select>
                </label>
                <label className="field">{t('access.minutes')}
                  <input type="text" inputMode="numeric" value={ask.minutes} aria-invalid={!!ask.minutes && Number.isNaN(minutes)} onChange={(e) => setAsk({ ...ask, minutes: e.target.value })} />
                </label>
                <label className="field">{t('access.reason')}
                  <textarea value={ask.reason} onChange={(e) => setAsk({ ...ask, reason: e.target.value })} required />
                </label>
                <button type="submit" disabled={busy || !ready}>{t('access.send')}</button>
                {alert('ask')}
              </form>
            )}
            {items.length === 0 ? <p className="muted">{t('access.none')}</p> : (
              <div className="table-box">
                <table>
                  <thead>
                    <tr>{(['agency', 'state', 'why', 'who', 'when'] as const).map((c) => <th key={c} scope="col">{t(`access.col.${c}`)}</th>)}</tr>
                  </thead>
                  <tbody>
                    {items.map((g) => {
                      const mine = g.requested_by === me?.id;
                      const open = act?.id === g.id ? act : null;
                      return (
                        <tr key={g.id} data-grant={g.id}>
                          <th scope="row">{name(g.tenant)}</th>
                          <td><span className={`chip state-${g.state}`}>{STATE[g.state] ? t(STATE[g.state]) : g.state}</span> {t('access.for_minutes', { n: g.minutes })}</td>
                          <td>{g.reason}</td>
                          <td>
                            {t('access.asked_by', { who: g.requested_email })}
                            {g.approved_email && <p className="muted">{t('access.approved_by', { who: g.approved_email })}</p>}
                          </td>
                          <td>
                            {g.state === 'waiting' ? t('access.lapses', { at: when(g.lapses_at) }) : g.state === 'live' ? t('access.until', { at: when(g.ends_at) }) : when(g.ended_at ?? g.ends_at ?? g.lapses_at)}
                            {acts && (g.state === 'waiting' || g.state === 'live') && (open ? (
                              <div className="access-act">
                                <label className="field">{t(open.what === 'end' ? 'access.end_reason' : 'access.approve_reason')}
                                  <textarea value={reason} onChange={(e) => setReason(e.target.value)} required />
                                </label>
                                <button type="button" disabled={busy || !reason.trim()} onClick={async () => {
                                  const ok = await send(g.id, () => call('POST', `/v1/platform/tenants/${encodeURIComponent(g.tenant)}/support/${encodeURIComponent(g.id)}/${open.what}`, token, '', { reason: reason.trim() }), () =>
                                    change(g, open.what === 'end' ? { state: 'revoked', ended_at: new Date().toISOString() } : { state: 'live', approved_by: me!.id, approved_email: me!.email }));
                                  if (ok) (setAct(null), setReason(''));
                                }}>{t(open.what === 'end' ? 'access.end' : 'access.approve')}</button>{' '}
                                <button type="button" onClick={() => (setAct(null), setReason(''), setError(null))}>{t('access.cancel')}</button>
                              </div>
                            ) : (
                              <p>
                                {g.state === 'waiting' && (mine ? <span className="muted">{t('access.yours')}</span> : <button type="button" disabled={busy} onClick={() => (setAct({ id: g.id, what: 'countersign' }), setReason(''))}>{t('access.approve')}</button>)}{' '}
                                <button type="button" disabled={busy} onClick={() => (setAct({ id: g.id, what: 'end' }), setReason(''))}>{t('access.end')}</button>
                              </p>
                            ))}
                            {alert(g.id)}
                            {g.state === 'live' && mine && (
                              <p><button type="button" aria-pressed={reading === g.id} onClick={() => setReading(reading === g.id ? null : g.id)}>{t('diagnostics.open')}</button></p>
                            )}
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
            {(() => {
              // only the operator's own live grant opens an agency's reports (the server says the same)
              const g = items.find((x) => x.id === reading && x.state === 'live' && x.requested_by === me?.id);
              return g && <DiagnosticsPanel key={g.id} tenant={g.tenant} grant={g.id} agency={name(g.tenant)} t={t} locale={locale} token={token} close={() => setReading(null)} ended={changed} />;
            })()}
          </section>
        );
      }}
    </Resourced>
  );
}
