import type { T } from '../i18n';
import { hashFor } from '../routes';
import type { Loaded } from '../source';
import { Resourced } from './state';

export type TenantRow = {
  id: string;
  name: string;
  domain: string;
  status: 'live' | 'setup' | 'suspended';
  pack: { name: string; version: string };
  time_zone: string;
  created_at: string;
  draft_changes: number;
};
export type TenantList = { items: TenantRow[] };

const STATUS = { live: 'tenants.status.live', setup: 'tenants.status.setup', suspended: 'tenants.status.suspended' } as const;

export function TenantsPage({ v, t, locale }: { v: Loaded<TenantList>; t: T; locale: string }) {
  const date = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeZone: 'UTC' });
  return (
    <Resourced v={v} t={t}>
      {(d) => (
        <div className="card table-box">
          <table>
            <thead>
              <tr>
                <th scope="col">{t('tenants.col.name')}</th>
                <th scope="col">{t('tenants.col.status')}</th>
                <th scope="col">{t('tenants.col.pack')}</th>
                <th scope="col">{t('tenants.col.domain')}</th>
                <th scope="col">{t('tenants.col.drafts')}</th>
                <th scope="col">{t('tenants.col.created')}</th>
              </tr>
            </thead>
            <tbody>
              {d.items.map((r) => (
                <tr key={r.id}>
                  <th scope="row">
                    <a href={hashFor({ console: 'agency', agency: r.id, page: 'home', operator: true })}>{r.name}</a>
                  </th>
                  <td>
                    <span className={`chip status-${r.status}`}>{STATUS[r.status] ? t(STATUS[r.status]) : r.status}</span>
                  </td>
                  <td>{`${r.pack.name} ${r.pack.version}`}</td>
                  <td>{r.domain}</td>
                  <td className="num">{r.draft_changes}</td>
                  <td>{date.format(new Date(r.created_at))}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Resourced>
  );
}
