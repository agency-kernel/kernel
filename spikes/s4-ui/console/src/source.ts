import { useEffect, useRef, useState } from 'react';
import { versionsFrom } from './versions';
import { goalsFrom } from './pages/figures';
import type { AccessItem, AccessMap } from './pages/roles';

declare const __CONSOLE_FIXTURES__: boolean;
/** True only in the `fixtures` build (dev, tests): see vite.config.ts. */
export const FIXTURES: boolean = __CONSOLE_FIXTURES__;

/**
 * Every endpoint the console reads. `live` is true once the endpoint has landed on kernel main: until then the
 * product build shows the page as not connected (it never falls back to the fixture), and the fixtures build reads
 * `fixtures/<fixture>.json`, which has the endpoint's planned shape. `adapt`, where set, turns the endpoint's answer
 * (and its fixture, which has the same shape) into what the pages read.
 */
export const RESOURCES = {
  tenants: { path: '/v1/platform/tenants', live: true, fixture: 'platform-tenants' },
  firstSettings: { path: '/v1/platform/tenant-settings', live: true, fixture: 'platform-tenant-settings' },
  operators: { path: '/v1/platform/operators', live: true, fixture: 'platform-operators' },
  health: { path: '/v1/platform/connections', live: true, fixture: 'platform-connections' },
  requests: { path: '/v1/platform/operator-requests', live: true, fixture: 'platform-operator-requests' },
  audit: { path: '/v1/platform/audit', live: true, fixture: 'platform-audit' },
  // the agency's own log; the fixture is the platform's, every agency's rows
  agencyAudit: { path: '/v1/audit', live: true, fixture: 'platform-audit' },
  failed: { path: '/v1/messages/failed', live: true, fixture: 'messages-failed' },
  values: { path: '/v1/platform/values', live: true, fixture: 'platform-values' },
  overview: { path: '/v1/platform/overview', live: true, fixture: 'platform-overview' },
  packs: { path: '/v1/platform/packs', live: true, fixture: 'platform-packs' },
  support: { path: '/v1/platform/support', live: true, fixture: 'platform-support' },
  grants: { path: '/v1/support-grants', live: true, fixture: 'support-grants' },
  settings: { path: '/v1/settings/explain', live: true, fixture: 'settings-explain' },
  theme: { path: '/v1/config/theme', live: true, fixture: 'config-theme' },
  modules: { path: '/v1/config/modules', live: true, fixture: 'config-modules' },
  messages: { path: '/v1/config/messages', live: true, fixture: 'config-messages' },
  automations: { path: '/v1/settings/automations', live: true, fixture: 'settings-automations' },
  versions: { path: '/v1/settings/versions', live: true, fixture: 'config-versions', adapt: versionsFrom },
  connections: { path: '/v1/settings/connections', live: true, fixture: 'settings-connections' },
  secrets: { path: '/v1/settings/secrets', live: true, fixture: 'settings-secrets' },
  popups: { path: '/v1/popups', live: true, fixture: 'popups' },
  roles: { path: '/v1/settings/access', live: true, fixture: 'settings-access' },
  // row k-metrics-list (K-RPT): not on main yet, so the product build shows the figures page as not connected
  metrics: { path: '/v1/metrics', live: false, fixture: 'metrics' },
  // the agency's own `metrics.goals`, which the figures page edits whole
  goals: { path: '/v1/settings/explain', live: true, fixture: 'settings-explain-goals', adapt: goalsFrom },
} as const;
export type Resource = keyof typeof RESOURCES;
const adapt = (name: Resource, j: unknown) => {
  const r = RESOURCES[name];
  return 'adapt' in r ? r.adapt(j) : j;
};

export type Loaded<D> =
  | { state: 'not-connected'; endpoint: string }
  | { state: 'loading' }
  | { state: 'error'; message: string; status?: number; code?: string }
  | { state: 'ok'; data: D };

// The fixture files, compiled in only when FIXTURES is true (the constant drops this branch from the product build).
const fixtureFiles: Record<string, () => Promise<unknown>> = FIXTURES
  ? import.meta.glob('../fixtures/*.json', { import: 'default' })
  : {};

export async function load(name: Resource, token: string | undefined, tenant = '', locale = ''): Promise<Loaded<unknown>> {
  const r = RESOURCES[name];
  if (FIXTURES) {
    const file = fixtureFiles[`../fixtures/${r.fixture}.json`];
    if (!file) return { state: 'error', message: `no fixture ${r.fixture}` };
    try {
      return { state: 'ok', data: adapt(name, await file()) };
    } catch (e) {
      return { state: 'error', message: e instanceof Error ? e.message : String(e) };
    }
  }
  // `live` is widened: a resource turns true when its endpoint lands
  if (!(r.live as boolean)) return { state: 'not-connected', endpoint: `GET ${r.path}` };
  try {
    // the server acts in the tenant the `X-Tenant` header names (crates/server/src/auth.rs)
    const headers: Record<string, string> = {};
    if (token) headers.authorization = `Bearer ${token}`;
    if (tenant) headers['x-tenant'] = tenant;
    // labels and help follow `?locale=` (English otherwise)
    const res = await fetch(locale && locale !== 'en' ? `${r.path}?locale=${encodeURIComponent(locale)}` : r.path, { headers });
    // the server's reason, when it gave one (`{ code, params, status }`)
    if (!res.ok) return { state: 'error', message: `${res.status}`, status: res.status, code: ((await res.json().catch(() => null)) as { code?: string } | null)?.code };
    return { state: 'ok', data: adapt(name, await res.json()) };
  } catch (e) {
    return { state: 'error', message: e instanceof Error ? e.message : String(e) };
  }
}

/**
 * One resource for a page; reloads when the resource, the token, the tenant or the language changes (a tenant's values
 * never show beside another tenant's draft). A new language keeps the shown data until its answer comes: the page
 * stays mounted, so what a person typed or chose on it stays too. With `enabled` false nothing is asked (loading).
 */
export function useResource<D>(name: Resource, token: string | undefined, tenant = '', locale = '', enabled = true, again = 0): Loaded<D> {
  const [v, setV] = useState<Loaded<D>>({ state: 'loading' });
  const asked = useRef('');
  useEffect(() => {
    let live = true;
    const what = JSON.stringify([name, token, tenant, enabled]);
    if (what !== asked.current) setV({ state: 'loading' });
    asked.current = what;
    if (!enabled) return;
    load(name, token, tenant, locale).then((x) => live && setV(x as Loaded<D>));
    return () => {
      live = false;
    };
    // `again`: ask once more (a publish made a new version), keeping what is shown until the answer comes
  }, [name, token, tenant, locale, enabled, again]);
  return v;
}

/**
 * One role, record type and action (`GET /v1/settings/access/check`): the kernel's decision, worded, with the labels of
 * its three names. The fixtures build answers from the same fixture as the page.
 */
export async function checkAccess(token: string | undefined, tenant: string, locale: string, role: string, entity: string, action: string): Promise<Loaded<AccessItem>> {
  if (FIXTURES) {
    const m = await load('roles', token, tenant, locale);
    if (m.state !== 'ok') return m as Loaded<AccessItem>;
    const x = (m.data as AccessMap).items.find((i) => i.role === role && i.entity === entity && i.action === action);
    return x ? { state: 'ok', data: x } : { state: 'error', message: '404', status: 404 };
  }
  const q = new URLSearchParams({ role, entity, action });
  if (locale && locale !== 'en') q.set('locale', locale);
  try {
    const headers: Record<string, string> = {};
    if (token) headers.authorization = `Bearer ${token}`;
    if (tenant) headers['x-tenant'] = tenant;
    const res = await fetch(`/v1/settings/access/check?${q}`, { headers });
    if (!res.ok) return { state: 'error', message: `${res.status}`, status: res.status, code: ((await res.json().catch(() => null)) as { code?: string } | null)?.code };
    return { state: 'ok', data: await res.json() };
  } catch (e) {
    return { state: 'error', message: e instanceof Error ? e.message : String(e) };
  }
}
