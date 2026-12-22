import type { Key } from './i18n';
import type { Resource } from './source';

/**
 * The two consoles. The agency console is what an agency's administrator uses; the platform console is the platform
 * team's. They share no menu: an agency administrator is never shown a platform link. Hiding grants nothing: the
 * server decides access on every call, whatever the menu shows.
 */
export type Console = 'platform' | 'agency';

/** A menu item: its link goes to its first page. */
export type Section = { id: string; console: Console; label: Key };

/** A page: `resource` is what it reads; `endpoint` is named while that is not connected (none: not built yet). */
export type Page = { id: string; console: Console; section: string; label: Key; resource?: Resource; endpoint?: string };

export const SECTIONS: readonly Section[] = [
  { id: 'home', console: 'platform', label: 'menu.platform.home' },
  { id: 'agencies', console: 'platform', label: 'menu.platform.agencies' },
  { id: 'versions', console: 'platform', label: 'menu.platform.versions' },
  { id: 'limits', console: 'platform', label: 'menu.platform.limits' },
  { id: 'support', console: 'platform', label: 'menu.platform.support' },
  { id: 'home', console: 'agency', label: 'menu.agency.home' },
  { id: 'look', console: 'agency', label: 'menu.agency.look' },
  { id: 'work', console: 'agency', label: 'menu.agency.work' },
  { id: 'messages', console: 'agency', label: 'menu.agency.messages' },
  { id: 'people', console: 'agency', label: 'menu.agency.people' },
  { id: 'connections', console: 'agency', label: 'menu.agency.connections' },
];

export const PAGES: readonly Page[] = [
  { id: 'home', console: 'platform', section: 'home', label: 'menu.platform.home', endpoint: 'GET /v1/platform/overview' },
  { id: 'agencies', console: 'platform', section: 'agencies', label: 'menu.platform.agencies', resource: 'tenants' },
  { id: 'versions', console: 'platform', section: 'versions', label: 'menu.platform.versions', endpoint: 'GET /v1/platform/packs' },
  { id: 'limits', console: 'platform', section: 'limits', label: 'menu.platform.limits', endpoint: 'GET /v1/platform/values' },
  { id: 'support', console: 'platform', section: 'support', label: 'menu.platform.support', endpoint: 'GET /v1/platform/audit' },
  { id: 'home', console: 'agency', section: 'home', label: 'menu.agency.home' },
  { id: 'theme', console: 'agency', section: 'look', label: 'page.tenant.theme', resource: 'theme' },
  { id: 'screens', console: 'agency', section: 'look', label: 'page.tenant.screens' },
  { id: 'terminology', console: 'agency', section: 'look', label: 'page.tenant.terminology' },
  { id: 'settings', console: 'agency', section: 'work', label: 'page.tenant.settings', resource: 'settings' },
  { id: 'modules', console: 'agency', section: 'work', label: 'page.tenant.modules', resource: 'modules' },
  { id: 'messages', console: 'agency', section: 'messages', label: 'menu.agency.messages', resource: 'messages' },
  { id: 'access', console: 'agency', section: 'people', label: 'menu.agency.people', endpoint: 'GET /v1/config/access' },
  { id: 'connections', console: 'agency', section: 'connections', label: 'menu.agency.connections' },
  // reached from the changes waiting to go live, not from the menu
  { id: 'publish', console: 'agency', section: 'publish', label: 'page.tenant.publish', resource: 'versions' },
];

/** Where the console is: `#/platform/<page>`, the platform console, or `#/agency/<agency>/<page>`, an agency's. */
export type Where = { console: 'platform'; page: string } | { console: 'agency'; agency: string; page: string };

const known = (c: Console, id: string | undefined) => PAGES.some((p) => p.console === c && p.id === id);

/**
 * The route of a hash. `home` is where the bare address goes: the signed-in agency's console when the sign-in named
 * one, else the platform console. `#/tenant/<agency>/<page>`, the earlier console's address that pages still link,
 * reads as the agency's page.
 */
export function route(hash: string, home: string): Where {
  const parts = hash.replace(/^#\/?/, '').split('/').map((p) => {
    try {
      return decodeURIComponent(p);
    } catch {
      return '';
    }
  });
  const agency = (id: string, page: string | undefined): Where => ({ console: 'agency', agency: id, page: known('agency', page) ? page! : 'home' });
  if ((parts[0] === 'agency' || parts[0] === 'tenant') && parts[1]) return agency(parts[1], parts[2]);
  if (parts[0] === 'platform' && known('platform', parts[1])) return { console: 'platform', page: parts[1] };
  return home ? agency(home, 'home') : { console: 'platform', page: 'home' };
}

export function hashFor(w: Where): string {
  return w.console === 'platform' ? `#/platform/${w.page}` : `#/agency/${encodeURIComponent(w.agency)}/${w.page}`;
}

/** A page of an agency's console. */
export const agencyHash = (agency: string, page: string) => hashFor({ console: 'agency', agency, page });
