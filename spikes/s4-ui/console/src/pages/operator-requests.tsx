import { useRef, useState } from 'react';
import { call, why } from '../draft';
import type { Key, T } from '../i18n';
import { FIXTURES, type Loaded } from '../source';
import { refused, Resourced } from './state';
import type { OperatorList } from './support';

/** One request of `GET /v1/platform/operator-requests` (crates/server/src/platform/requests.rs, ADR 029 item 1). */
export type OperatorRequest = {
  id: string; kind: 'add' | 'remove'; state: string; operator: string | null; email: string; role: string; reason: string;
  requested_by: string; requested_email: string; requested_at: string; lapses_at: string; approved_by: string | null;
  approved_email: string | null; approved_at: string | null; ended_at: string | null; ended_by: string | null; used_at: string | null;
};
export type OperatorRequests = { items: OperatorRequest[] };

const ROLES = ['platform_admin', 'support', 'read_only'] as const;
const STATE: Record<string, Key> = { waiting: 'team.state.waiting', live: 'team.state.live', used: 'team.state.used', lapsed: 'team.state.lapsed', revoked: 'team.state.revoked' };
const REFUSAL: Record<string, Key> = {
  'platform.own_request': 'team.refused.own_request', 'platform.grant_not_waiting': 'team.refused.gone', 'platform.no_request': 'team.refused.gone',
  'platform.operator_exists': 'team.refused.exists', 'platform.last_admins': 'team.refused.last_admins', 'platform.not_allowed': 'team.refused.not_allowed',
  'platform.unknown_operator': 'team.refused.gone',
};
const GONE = ['platform.grant_not_waiting', 'platform.no_request', 'platform.unknown_operator'];

/**
 * Who runs the platform: a platform admin asks to invite an address with a role, or to remove an operator, with a
 * reason; a second admin approves (always for an invitation and for an admin's removal); either takes one back. The
 * invited person then joins by signing in. Only platform admins act, the others see the list; the server decides.
 */
export function Requests({ v, team, t, locale, token, changed }: { v: Loaded<OperatorRequests>; team: Loaded<OperatorList>; t: T; locale: string; token?: string; changed: () => void }) {
  const people = team.state === 'ok' ? team.data.items : [];
  const me = people.find((o) => o.you);
  const admin = me?.role === 'platform_admin';
  const [invite, setInvite] = useState({ email: '', role: '', reason: '' });
  const [out, setOut] = useState({ operator: '', reason: '' });
  const [act, setAct] = useState<{ id: string; what: 'countersign' | 'end' } | null>(null);
  const [reason, setReason] = useState('');
  const [error, setError] = useState<{ at: string; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [local, setLocal] = useState<OperatorRequest[] | null>(null); // the fixtures build changes the shown rows only
  const sending = useRef(false);
  const at = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: 'UTC' });
  const when = (s: string | null) => (s ? t('activity.at', { at: at.format(new Date(s)) }) : '—');
  const send = async (where: string, go: () => Promise<unknown>, fixture: () => void) => {
    if (sending.current) return false;
    sending.current = true;
    setBusy(true);
    setError(null);
    try {
      if (FIXTURES) fixture();
      else (await go(), changed());
      return true;
    } catch (e) {
      const w = why(e);
      if (w.code && GONE.includes(w.code)) changed(); // the list is out of date: read it again
      setError({ at: where, text: w.code && REFUSAL[w.code] ? t(REFUSAL[w.code]) : refused(w, t) });
      return false;
    } finally {
      sending.current = false;
      setBusy(false);
    }
  };
  const alert = (where: string) => error?.at === where && <p className="error" role="alert">{error.text}</p>;
  const role = (r: string) => t(`support.role.${r}` as Key);
  return (
    <Resourced v={v} t={t}>
      {(listed) => {
        const items = local ?? listed.items;
        const asked = (q: Partial<OperatorRequest>) => setLocal([{ id: `local-${items.length}`, kind: 'add', state: 'waiting', operator: null, email: '', role: '', reason: '', requested_by: me!.id, requested_email: me!.email, requested_at: new Date().toISOString(), lapses_at: new Date(Date.now() + 864e5).toISOString(), approved_by: null, approved_email: null, approved_at: null, ended_at: null, ended_by: null, used_at: null, ...q }, ...items]);
        const change = (q: OperatorRequest, to: Partial<OperatorRequest>) => setLocal(items.map((x) => (x.id === q.id ? { ...x, ...to } : x)));
        return (
          <section className="card" data-section="operator-requests">
            <h2>{t('team.title')}</h2>
            <p className="muted">{t('team.note')}</p>
            {admin && (
              <div className="team-asks">
                <form onSubmit={async (e) => {
                  e.preventDefault();
                  const body = { email: invite.email.trim(), role: invite.role, reason: invite.reason.trim() };
                  if (await send('invite', () => call('POST', '/v1/platform/operator-requests', token, '', body), () => asked(body))) setInvite({ email: '', role: '', reason: '' });
                }}>
                  <h3>{t('team.invite')}</h3>
                  <label className="field">{t('team.email')} <input type="email" value={invite.email} onChange={(e) => setInvite({ ...invite, email: e.target.value })} required /></label>
                  <label className="field">{t('team.role')} <select value={invite.role} onChange={(e) => setInvite({ ...invite, role: e.target.value })} required><option value="">—</option>{ROLES.map((r) => <option key={r} value={r}>{role(r)}</option>)}</select></label>
                  <label className="field">{t('team.reason')} <textarea value={invite.reason} onChange={(e) => setInvite({ ...invite, reason: e.target.value })} required /></label>
                  <button type="submit" disabled={busy || !invite.email.trim() || !invite.role || !invite.reason.trim()}>{t('team.send')}</button>
                  {alert('invite')}
                </form>
                <form onSubmit={async (e) => {
                  e.preventDefault();
                  const who = people.find((o) => o.id === out.operator);
                  const body = { operator: out.operator, reason: out.reason.trim() };
                  if (await send('remove', () => call('POST', '/v1/platform/operator-requests', token, '', body), () => asked({ ...body, kind: 'remove', email: who?.email ?? '', role: who?.role ?? '' }))) setOut({ operator: '', reason: '' });
                }}>
                  <h3>{t('team.remove')}</h3>
                  <p className="muted">{t('team.remove_note')}</p>
                  <label className="field">{t('team.who')} <select value={out.operator} onChange={(e) => setOut({ ...out, operator: e.target.value })} required><option value="">—</option>{people.filter((o) => !o.you).map((o) => <option key={o.id} value={o.id}>{`${o.email} · ${role(o.role)}`}</option>)}</select></label>
                  <label className="field">{t('team.reason')} <textarea value={out.reason} onChange={(e) => setOut({ ...out, reason: e.target.value })} required /></label>
                  <button type="submit" disabled={busy || !out.operator || !out.reason.trim()}>{t('team.send')}</button>
                  {alert('remove')}
                </form>
              </div>
            )}
            {items.length === 0 ? <p className="muted">{t('team.none')}</p> : (
              <div className="table-box">
                <table>
                  <thead>
                    <tr>{(['what', 'state', 'why', 'who', 'when'] as const).map((c) => <th key={c} scope="col">{t(`team.col.${c}`)}</th>)}</tr>
                  </thead>
                  <tbody>
                    {items.map((q) => {
                      const open = act?.id === q.id ? act : null;
                      const can = admin && (q.state === 'waiting' || q.state === 'live');
                      return (
                        <tr key={q.id} data-request={q.id}>
                          <th scope="row">{t(q.kind === 'add' ? 'team.adds' : 'team.removes', { who: q.email, role: role(q.role) })}</th>
                          <td><span className={`chip state-${q.state}`}>{STATE[q.state] ? t(STATE[q.state]) : q.state}</span></td>
                          <td>{q.reason}</td>
                          <td>
                            {t('access.asked_by', { who: q.requested_email })}
                            {q.approved_email && <p className="muted">{t('access.approved_by', { who: q.approved_email })}</p>}
                          </td>
                          <td>
                            {q.state === 'waiting' || q.state === 'live' ? t('team.lapses', { at: when(q.lapses_at) }) : when(q.used_at ?? q.ended_at ?? q.lapses_at)}
                            {q.kind === 'add' && q.state === 'live' && <label className="field">{t('team.link', { who: q.email })} <input readOnly value={`${location.origin}${location.pathname}#/platform/join/${encodeURIComponent(q.id)}`} onFocus={(e) => e.target.select()} /></label>}
                            {can && (open ? (
                              <div className="access-act">
                                <label className="field">{t(open.what === 'end' ? 'team.end_reason' : 'access.approve_reason')} <textarea value={reason} onChange={(e) => setReason(e.target.value)} required /></label>
                                <button type="button" disabled={busy || !reason.trim()} onClick={async () => {
                                  const ok = await send(q.id, () => call('POST', `/v1/platform/operator-requests/${encodeURIComponent(q.id)}/${open.what}`, token, '', { reason: reason.trim() }), () =>
                                    change(q, open.what === 'end' ? { state: 'revoked', ended_at: new Date().toISOString() } : { state: q.kind === 'add' ? 'live' : 'used', approved_by: me!.id, approved_email: me!.email }));
                                  if (ok) (setAct(null), setReason(''));
                                }}>{t(open.what === 'end' ? 'team.end' : 'access.approve')}</button>{' '}
                                <button type="button" onClick={() => (setAct(null), setReason(''), setError(null))}>{t('access.cancel')}</button>
                              </div>
                            ) : (
                              <p>
                                {q.state === 'waiting' && (q.requested_by === me?.id ? <span className="muted">{t('access.yours')}</span> : <button type="button" disabled={busy} onClick={() => (setAct({ id: q.id, what: 'countersign' }), setReason(''))}>{t('access.approve')}</button>)}{' '}
                                <button type="button" disabled={busy} onClick={() => (setAct({ id: q.id, what: 'end' }), setReason(''))}>{t('team.end')}</button>
                              </p>
                            ))}
                            {alert(q.id)}
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        );
      }}
    </Resourced>
  );
}
