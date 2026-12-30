import type { Key } from './i18n';
import type { Resource } from './source';

/**
 * The two consoles. The agency console is what an agency's administrator uses; the platform console is the platform
 * team's. They share no menu: an agency administrator is never shown a platform link. Hiding grants nothing: the
 * server decides access on every call, whatever the menu shows.
 */
export type Console = 'platform' | 'agency';

/** A menu item. Its pages show as tabs when there is more than one. */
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
  { id: 'forms', console: 'agency', label: 'menu.agency.forms' },
  { id: 'work', console: 'agency', label: 'menu.agency.work' },
  { id: 'messages', console: 'agency', label: 'menu.agency.messages' },
  { id: 'people', console: 'agency', label: 'menu.agency.people' },
  { id: 'connections', console: 'agency', label: 'menu.agency.connections' },
];

export const PAGES: readonly Page[] = [
  { id: 'home', console: 'platform', section: 'home', label: 'menu.platform.home', resource: 'overview' },
  { id: 'agencies', console: 'platform', section: 'agencies', label: 'menu.platform.agencies', resource: 'tenants' },
  { id: 'connections', console: 'platform', section: 'agencies', label: 'page.platform.connections', resource: 'health' },
  { id: 'versions', console: 'platform', section: 'versions', label: 'menu.platform.versions', resource: 'packs' },
  { id: 'limits', console: 'platform', section: 'limits', label: 'menu.platform.limits', resource: 'values' },
  { id: 'support', console: 'platform', section: 'support', label: 'menu.platform.support', resource: 'operators' },
  { id: 'home', console: 'agency', section: 'home', label: 'menu.agency.home' },
  { id: 'theme', console: 'agency', section: 'look', label: 'page.tenant.theme', resource: 'theme' },
  { id: 'screens', console: 'agency', section: 'look', label: 'page.tenant.screens' },
  { id: 'filters', console: 'agency', section: 'look', label: 'page.tenant.filters' },
  { id: 'terminology', console: 'agency', section: 'look', label: 'page.tenant.terminology' },
  { id: 'help', console: 'agency', section: 'look', label: 'page.tenant.help' },
  { id: 'public', console: 'agency', section: 'look', label: 'page.tenant.public' },
  // the pack's forms through the screen overlays; the agency's own fields and rules follow (k-tenant-fields,
  // k-form-rules-settings)
  { id: 'forms', console: 'agency', section: 'forms', label: 'page.tenant.forms' },
  { id: 'lists', console: 'agency', section: 'forms', label: 'page.tenant.lists' },
  { id: 'settings', console: 'agency', section: 'work', label: 'page.tenant.settings', resource: 'settings' },
  { id: 'modules', console: 'agency', section: 'work', label: 'page.tenant.modules', resource: 'modules' },
  { id: 'figures', console: 'agency', section: 'work', label: 'page.tenant.figures', resource: 'metrics' },
  { id: 'messages', console: 'agency', section: 'messages', label: 'menu.agency.messages', resource: 'messages' },
  { id: 'popups', console: 'agency', section: 'messages', label: 'page.tenant.popups', resource: 'popups' },
  { id: 'access', console: 'agency', section: 'people', label: 'menu.agency.people', resource: 'roles' },
  { id: 'support', console: 'agency', section: 'people', label: 'page.tenant.support', resource: 'grants' },
  { id: 'connections', console: 'agency', section: 'connections', label: 'menu.agency.connections', resource: 'connections' },
  // reached from the changes waiting to go live, not from the menu
  { id: 'publish', console: 'agency', section: 'publish', label: 'page.tenant.publish', resource: 'versions' },
];

/**
 * Where the console is:
 * - `#/platform/<page>`: the platform console;
 * - `#/agency/<agency>/<page>`: an agency's own console;
 * - `#/platform/agencies/<agency>/<page>`: the same agency console, opened by the platform team (`operator`), under a
 *   banner that names the agency.
 */
export type Where =
  | { console: 'platform'; page: string }
  | { console: 'agency'; agency: string; page: string; operator: boolean };

/** Addresses of the earlier single console, and the page each one is now. */
const OLD_PLATFORM: Record<string, string> = { overview: 'home', tenants: 'agencies', packs: 'versions', defaults: 'limits', audit: 'support' };
const OLD_AGENCY: Record<string, string> = { overview: 'home' };

const known = (c: Console, id: string | undefined) => PAGES.some((p) => p.console === c && p.id === id);

/**
 * The route of a hash. `home` is where the bare address goes: the signed-in agency's console when the sign-in named
 * one, else the platform console. `from` is where the console was. `redirect` is set when the hash is an old or
 * partial address: the console replaces it.
 */
export function route(hash: string, home: string, from?: Where): { where: Where; redirect?: string } {
  const parts = hash.replace(/^#\/?/, '').split('/').map((p) => {
    try {
      return decodeURIComponent(p);
    } catch {
      return '';
    }
  });
  const agency = (id: string, page: string | undefined, operator: boolean): Where => ({
    console: 'agency',
    agency: id,
    page: known('agency', page) ? page! : 'home',
    operator,
  });
  let where: Where;
  if (parts[0] === 'agency' && parts[1]) where = agency(parts[1], parts[2], false);
  else if (parts[0] === 'platform' && parts[1] === 'agencies' && parts[2]) where = agency(parts[2], parts[3], true);
  else if (parts[0] === 'platform' && known('platform', parts[1])) where = { console: 'platform', page: parts[1] };
  else if (parts[0] === 'platform' && parts[1] && OLD_PLATFORM[parts[1]]) where = { console: 'platform', page: OLD_PLATFORM[parts[1]] };
  // the earlier console's tenant pages: the agency's own console only for the agency the sign-in named, and never
  // when followed from the platform team's view (pages that still link the old address keep the banner)
  else if (parts[0] === 'tenant' && parts[1]) {
    const viewing = from?.console === 'agency' && from.operator;
    where = agency(parts[1], OLD_AGENCY[parts[2] ?? ''] ?? parts[2], parts[1] !== home || viewing);
  }
  else if (home) where = agency(home, 'home', false);
  else where = { console: 'platform', page: 'home' };
  const canonical = hashFor(where);
  return canonical === hash ? { where } : { where, redirect: canonical };
}

export function hashFor(w: Where): string {
  if (w.console === 'platform') return `#/platform/${w.page}`;
  const id = encodeURIComponent(w.agency);
  return w.operator ? `#/platform/agencies/${id}/${w.page}` : `#/agency/${id}/${w.page}`;
}

/** A page of the agency shown now, in the same console (the banner stays when the platform team is looking). */
export function agencyHash(agency: string, page: string): string {
  return hashFor({ console: 'agency', agency, page, operator: location.hash.startsWith('#/platform/agencies/') });
}
