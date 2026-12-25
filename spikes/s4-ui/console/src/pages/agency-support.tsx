import { useRef, useState } from 'react';
import { call, why } from '../draft';
import type { Key, T } from '../i18n';
import { FIXTURES, type Loaded } from '../source';
import { refused, Resourced } from './state';

/** One grant of `GET /v1/support-grants` (crates/server/src/platform/support.rs `of_tenant`): this agency's only. */
export type AgencyGrant = {
  id: string; state: string; reason: string; minutes: number; needs_second: boolean; requested_email: string;
  requested_at: string; lapses_at: string; approved_email: string | null; ends_at: string | null; ended_at: string | null;
  ended_by_operator: boolean | null;
};
export type AgencyGrants = { items: AgencyGrant[] };

const STATE: Record<string, Key> = { waiting: 'grants.state.waiting', live: 'grants.state.live', over: 'grants.state.over', lapsed: 'grants.state.lapsed', revoked: 'grants.state.revoked' };

/**
 * Who from the platform asked to see this agency's records, why and for how long; the agency's admins end one at any
 * time. The server decides who sees the list and who may end one (the settings rights, a role over the whole agency).
 */
export function AgencySupportPage({ v, t, locale, token, tenant, changed }: { v: Loaded<AgencyGrants>; t: T; locale: string; token?: string; tenant: string; changed: () => void }) {
  const [open, setOpen] = useState<string | null>(null);
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ at: string; text: string } | null>(null);
  const [ended, setEnded] = useState<Record<string, string>>({}); // the fixtures build changes the shown rows only
  const sending = useRef(false);
  const at = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: 'UTC' });
  const when = (s: string | null) => (s ? t('activity.at', { at: at.format(new Date(s)) }) : '—'); // grants last minutes: say the clock
  const end = async (g: AgencyGrant) => {
    if (sending.current) return;
    sending.current = true;
    setBusy(true);
    setError(null);
    try {
      // ending never waits for words: a reason only if one is given
      const body = reason.trim() ? { reason: reason.trim() } : {};
      if (FIXTURES) setEnded({ ...ended, [g.id]: new Date().toISOString() });
      else await call('POST', `/v1/support-grants/${encodeURIComponent(g.id)}/end`, token, tenant, body);
      setOpen(null);
      setReason('');
      if (!FIXTURES) changed();
    } catch (e) {
      // over, lapsed or ended meanwhile: the agency's route answers 404 record.not_found (no_grant is the operators')
      const gone = why(e).code === 'record.not_found';
      setError({ at: g.id, text: gone ? t('grants.refused.gone') : refused(why(e), t) });
      if (gone) changed();
    } finally {
      sending.current = false;
      setBusy(false);
    }
  };
  return (
    <Resourced v={v} t={t}>
      {(d) => (
        <section className="card" data-section="agency-support">
          <h2>{t('grants.title')}</h2>
          <p className="muted">{t('grants.note')}</p>
          {d.items.length === 0 ? <p className="muted">{t('grants.none')}</p> : (
            <div className="table-box">
              <table>
                <thead>
                  <tr>{(['who', 'why', 'state', 'when'] as const).map((c) => <th key={c} scope="col">{t(`grants.col.${c}`)}</th>)}</tr>
                </thead>
                <tbody>
                  {d.items.map((listed) => {
                    const g = ended[listed.id] ? { ...listed, state: 'revoked', ended_at: ended[listed.id] } : listed;
                    const can = g.state === 'waiting' || g.state === 'live';
                    return (
                      <tr key={g.id} data-grant={g.id}>
                        <th scope="row">
                          {g.requested_email}
                          {g.approved_email && <p className="muted">{t('grants.approved_by', { who: g.approved_email })}</p>}
                        </th>
                        <td>{g.reason}</td>
                        <td><span className={`chip state-${g.state}`}>{STATE[g.state] ? t(STATE[g.state]) : g.state}</span> {t('grants.for_minutes', { n: g.minutes })}</td>
                        <td>
                          {g.state === 'waiting' ? t('grants.lapses', { at: when(g.lapses_at) }) : g.state === 'live' ? t('grants.until', { at: when(g.ends_at) }) : when(g.ended_at ?? g.ends_at ?? g.lapses_at)}
                          {g.state === 'revoked' && g.ended_by_operator === false && <p className="muted">{t('grants.ended_by_you')}</p>}
                          {can && (open === g.id ? (
                            <div className="grant-end">
                              <label className="field">{t('grants.end_reason')}
                                <textarea value={reason} onChange={(e) => setReason(e.target.value)} />
                              </label>
                              <button type="button" disabled={busy} onClick={() => end(g)}>{t('grants.end')}</button>{' '}
                              <button type="button" onClick={() => (setOpen(null), setReason(''), setError(null))}>{t('grants.cancel')}</button>
                            </div>
                          ) : (
                            <p><button type="button" disabled={busy} onClick={() => (setOpen(g.id), setReason(''))}>{t('grants.end')}</button></p>
                          ))}
                          {error?.at === g.id && <p className="error" role="alert">{error.text}</p>}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </section>
      )}
    </Resourced>
  );
}
