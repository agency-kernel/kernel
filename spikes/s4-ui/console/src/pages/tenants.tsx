import { useRef, useState } from 'react';
import { call, why } from '../draft';
import type { Key, T } from '../i18n';
import { hashFor } from '../routes';
import { FIXTURES, type Loaded } from '../source';
import { refused, Resourced } from './state';

/** One agency in `GET /v1/platform/tenants` (crates/server/src/platform/tenants.rs): metadata only, none of its records. */
export type TenantRow = {
  id: string;
  name: string;
  /** `production`, `staging` or `test` */
  environment: string;
  /** where its rows live (ADR 003): `shared`, `own_schema`, `own_database` or `moving` */
  placement: string;
  suspended: boolean;
  /** since when nobody gets in; null while open */
  suspended_at: string | null;
};
export type TenantList = { items: TenantRow[] };

const ENVIRONMENT: Record<string, Key> = {
  production: 'tenants.environment.production',
  staging: 'tenants.environment.staging',
  test: 'tenants.environment.test',
};
const PLACEMENT: Record<string, Key> = {
  shared: 'tenants.placement.shared',
  own_schema: 'tenants.placement.own_schema',
  own_database: 'tenants.placement.own_database',
  moving: 'tenants.placement.moving',
};
/** A value the console has no words for yet shows as the server sent it, never as another value. */
export const environmentOf = (r: TenantRow, t: T) => (ENVIRONMENT[r.environment] ? t(ENVIRONMENT[r.environment]) : r.environment);
export const placementOf = (r: TenantRow, t: T) => (PLACEMENT[r.placement] ? t(PLACEMENT[r.placement]) : r.placement);

/** Open or suspended, as a chip; a suspended agency says since when. */
export function TenantState({ r, t, locale }: { r: TenantRow; t: T; locale: string }) {
  if (!r.suspended) return <span className="chip status-live">{t('tenants.status.live')}</span>;
  const at = r.suspended_at ? new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeZone: 'UTC' }).format(new Date(r.suspended_at)) : '';
  return <span className="chip status-suspended">{at ? t('tenants.status.suspended_since', { at }) : t('tenants.status.suspended')}</span>;
}

/** `PUT /v1/platform/tenants/{id}/status`: the agency as it now is. The fixtures build changes the shown row only. */
async function setStatus(r: TenantRow, suspended: boolean, reason: string, token: string | undefined): Promise<TenantRow> {
  if (FIXTURES) return { ...r, suspended, suspended_at: suspended ? new Date().toISOString() : null };
  // the platform's own route: no agency, so no X-Tenant
  return (await call('PUT', `/v1/platform/tenants/${encodeURIComponent(r.id)}/status`, token, '', { suspended, reason })) as TenantRow;
}

/**
 * The platform's agencies. A platform admin (the only role the operator policies let change it,
 * crates/kernel/src/platform/operators.cedar) can suspend one, which closes it to all its people, or let it back in;
 * either with a reason, which the platform's audit log keeps.
 */
export function TenantsPage({ v, t, locale, token, admin, onChanged }: {
  v: Loaded<TenantList>;
  t: T;
  locale: string;
  token?: string;
  admin: boolean;
  /** the agency as the server answered: kept above the page, so its card and this list agree after a visit */
  onChanged: (r: TenantRow) => void;
}) {
  const [open, setOpen] = useState('');
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  // set at once, not on the next draw: two clicks in one tick send one change
  const sending = useRef(false);
  const [error, setError] = useState<{ id: string; text: string } | null>(null);
  const start = (id: string) => {
    setOpen(open === id ? '' : id);
    setReason('');
    setError(null);
  };
  const submit = async (r: TenantRow) => {
    if (sending.current || !reason.trim()) return;
    sending.current = true;
    setBusy(true);
    setError(null);
    try {
      const now = await setStatus(r, !r.suspended, reason.trim(), token);
      onChanged(now);
      setOpen('');
    } catch (e) {
      setError({ id: r.id, text: refused(why(e), t) });
    } finally {
      sending.current = false;
      setBusy(false);
    }
  };
  return (
    <Resourced v={v} t={t}>
      {(d) => (
        <div className="card table-box">
          <table>
            <thead>
              <tr>
                <th scope="col">{t('tenants.col.name')}</th>
                <th scope="col">{t('tenants.col.status')}</th>
                <th scope="col">{t('tenants.col.environment')}</th>
                <th scope="col">{t('tenants.col.placement')}</th>
                {admin && <th scope="col"><span className="sr-only">{t('tenants.col.change')}</span></th>}
              </tr>
            </thead>
            <tbody>
              {d.items.map((r) => {
                return [
                  <tr key={r.id} data-tenant={r.id}>
                    <th scope="row">
                      <a href={hashFor({ console: 'agency', agency: r.id, page: 'home', operator: true })}>{r.name}</a>
                    </th>
                    <td>
                      <TenantState r={r} t={t} locale={locale} />
                    </td>
                    <td>{environmentOf(r, t)}</td>
                    <td>{placementOf(r, t)}</td>
                    {admin && (
                      <td>
                        {/* one change at a time: another row opened meanwhile would hide the first one's answer */}
                        <button type="button" aria-expanded={open === r.id} disabled={busy} onClick={() => start(r.id)}>
                          {t(r.suspended ? 'tenants.let_in' : 'tenants.suspend')}
                        </button>
                      </td>
                    )}
                  </tr>,
                  admin && open === r.id && (
                    <tr key={`${r.id}-change`} className="change-row" data-change={r.id}>
                      <td colSpan={5}>
                        <p>{t(r.suspended ? 'tenants.let_in_effect' : 'tenants.suspend_effect', { name: r.name })}</p>
                        <label className="field">
                          {t('tenants.reason')}
                          <textarea value={reason} onChange={(e) => setReason(e.target.value)} required />
                        </label>
                        <button type="button" className="primary" disabled={busy || !reason.trim()} onClick={() => submit(r)}>
                          {t(r.suspended ? 'tenants.let_in_confirm' : 'tenants.suspend_confirm', { name: r.name })}
                        </button>{' '}
                        <button type="button" onClick={() => start('')} disabled={busy}>
                          {t('tenants.cancel')}
                        </button>
                        {error?.id === r.id && <p className="error" role="alert">{error.text}</p>}
                      </td>
                    </tr>
                  ),
                ];
              })}
            </tbody>
          </table>
        </div>
      )}
    </Resourced>
  );
}
