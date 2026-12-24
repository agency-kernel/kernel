import type { Key, T } from '../i18n';
import { hashFor } from '../routes';
import type { Loaded } from '../source';
import { Resourced } from './state';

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

export function TenantsPage({ v, t, locale }: { v: Loaded<TenantList>; t: T; locale: string }) {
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
              </tr>
            </thead>
            <tbody>
              {d.items.map((r) => (
                <tr key={r.id} data-tenant={r.id}>
                  <th scope="row">
                    <a href={hashFor({ console: 'agency', agency: r.id, page: 'home', operator: true })}>{r.name}</a>
                  </th>
                  <td>
                    <TenantState r={r} t={t} locale={locale} />
                  </td>
                  <td>{environmentOf(r, t)}</td>
                  <td>{placementOf(r, t)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Resourced>
  );
}
