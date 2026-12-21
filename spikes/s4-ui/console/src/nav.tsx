import type { T } from './i18n';
import { hashFor, PAGES, type Where } from './routes';

export type TenantChoice = { id: string; name: string };

/** The dark side navigation: platform pages, then the tenant switcher and the chosen tenant's pages. */
export function Nav({ where, tenant, tenants, t, open, onSignOut }: {
  where: Where;
  tenant: string;
  tenants: readonly TenantChoice[];
  t: T;
  open: boolean;
  onSignOut: () => void;
}) {
  const current = (group: string, id: string) => where.group === group && where.page === id;
  const link = (group: 'platform' | 'tenant', id: string, label: string) => (
    <li key={`${group}.${id}`}>
      <a
        className="nav-link"
        href={hashFor(group === 'tenant' ? { group, tenant, page: id } : { group, page: id })}
        aria-current={current(group, id) ? 'page' : undefined}
        aria-disabled={group === 'tenant' && !tenant ? true : undefined}
      >
        {label}
      </a>
    </li>
  );
  const switchTo = (id: string) => {
    location.hash = hashFor({ group: 'tenant', tenant: id, page: where.group === 'tenant' ? where.page : 'overview' });
  };
  return (
    <nav className={`side${open ? ' open' : ''}`} aria-label={t('nav.label')} id="console-nav">
      <h2 className="group">{t('nav.platform')}</h2>
      <ul>{PAGES.filter((p) => p.group === 'platform').map((p) => link('platform', p.id, t(p.label)))}</ul>
      <h2 className="group">{t('nav.tenant')}</h2>
      <label className="switcher">
        <span className="sr-only">{t('nav.tenant_switcher')}</span>
        <select value={tenant} onChange={(e) => switchTo(e.target.value)} data-testid="tenant-switcher">
          {!tenant && <option value="">{t('tenant.none')}</option>}
          {tenants.map((c) => (
            <option key={c.id} value={c.id}>
              {c.name}
            </option>
          ))}
        </select>
      </label>
      {tenant && <ul>{PAGES.filter((p) => p.group === 'tenant').map((p) => link('tenant', p.id, t(p.label)))}</ul>}
      <button type="button" className="sign-out" onClick={onSignOut}>
        {t('signout.action')}
      </button>
    </nav>
  );
}
