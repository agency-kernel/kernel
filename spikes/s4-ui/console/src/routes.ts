import type { Key } from './i18n';
import type { Resource } from './source';

/** The console's pages, in navigation order. `resource` is what the page reads (none yet: not connected). */
export type Page = { id: string; group: 'platform' | 'tenant'; label: Key; resource?: Resource; endpoint: string };

export const PAGES: readonly Page[] = [
  { id: 'overview', group: 'platform', label: 'page.platform.overview', endpoint: 'GET /v1/platform/overview' },
  { id: 'tenants', group: 'platform', label: 'page.platform.tenants', resource: 'tenants', endpoint: 'GET /v1/platform/tenants' },
  { id: 'packs', group: 'platform', label: 'page.platform.packs', endpoint: 'GET /v1/platform/packs' },
  { id: 'defaults', group: 'platform', label: 'page.platform.defaults', endpoint: 'GET /v1/platform/values' },
  { id: 'audit', group: 'platform', label: 'page.platform.audit', endpoint: 'GET /v1/platform/audit' },
  { id: 'overview', group: 'tenant', label: 'page.tenant.overview', endpoint: 'GET /v1/settings/explain' },
  { id: 'settings', group: 'tenant', label: 'page.tenant.settings', resource: 'settings', endpoint: 'GET /v1/settings/explain' },
  { id: 'theme', group: 'tenant', label: 'page.tenant.theme', resource: 'theme', endpoint: 'GET /v1/config/theme' },
  { id: 'modules', group: 'tenant', label: 'page.tenant.modules', resource: 'modules', endpoint: 'GET /v1/config/modules' },
  { id: 'access', group: 'tenant', label: 'page.tenant.access', endpoint: 'GET /v1/config/access' },
  { id: 'screens', group: 'tenant', label: 'page.tenant.screens', endpoint: 'GET /v1/screen-overlays' },
  { id: 'terminology', group: 'tenant', label: 'page.tenant.terminology', endpoint: 'GET /v1/screen-overlays' },
  { id: 'messages', group: 'tenant', label: 'page.tenant.messages', resource: 'messages', endpoint: 'GET /v1/config/messages' },
  { id: 'publish', group: 'tenant', label: 'page.tenant.publish', resource: 'versions', endpoint: 'GET /v1/config/versions' },
];

/** Where the console is: `#/platform/<page>` or `#/tenant/<tenant id>/<page>`. Anything else: the platform overview. */
export type Where = { group: 'platform'; page: string } | { group: 'tenant'; tenant: string; page: string };

export function parseHash(hash: string): Where {
  const parts = hash.replace(/^#\/?/, '').split('/').map((p) => {
    try {
      return decodeURIComponent(p);
    } catch {
      return '';
    }
  });
  const known = (group: Page['group'], id: string | undefined) => PAGES.some((p) => p.group === group && p.id === id);
  if (parts[0] === 'tenant' && parts[1] && known('tenant', parts[2])) return { group: 'tenant', tenant: parts[1], page: parts[2] };
  if (parts[0] === 'tenant' && parts[1] && !parts[2]) return { group: 'tenant', tenant: parts[1], page: 'overview' };
  if (parts[0] === 'platform' && known('platform', parts[1])) return { group: 'platform', page: parts[1] };
  return { group: 'platform', page: 'overview' };
}

export function hashFor(w: Where): string {
  return w.group === 'tenant' ? `#/tenant/${encodeURIComponent(w.tenant)}/${w.page}` : `#/platform/${w.page}`;
}
