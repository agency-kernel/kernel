import { FIXTURES } from '../source';
import type { Catalogue, Cost, Value } from './filters-model';
import { emptyDoc, type Doc, type Overlays, type Screen } from './model';

/**
 * The Screens endpoints (ADR 030; on kernel main since the screens stack landed). The product build reads them; the
 * fixtures build reads `fixtures/*.json` (the endpoints' shapes) and keeps the draft in the tab's sessionStorage.
 */
export const LIVE = true;
export const OVERLAYS = '/v1/screen-overlays';

export type Got<D> = { state: 'not-connected' } | { state: 'loading' } | { state: 'error'; message: string } | { state: 'ok'; data: D };

const files: Record<string, () => Promise<unknown>> = FIXTURES ? import.meta.glob('./fixtures/*.json', { import: 'default' }) : {};
const draftKey = (tenant: string) => `console.screens.draft.${tenant}`;

async function fixture<D>(name: string): Promise<Got<D>> {
  const f = files[`./fixtures/${name}.json`];
  return f ? { state: 'ok', data: (await f()) as D } : { state: 'error', message: `no fixture ${name}` };
}

// The server acts in the agency the `X-Tenant` header names (crates/server/src/auth.rs): a sign-in that may open
// several agencies reads and saves the one on screen, never the one its token names (review #109).
async function call<D>(token: string, tenant: string, method: string, path: string, body?: unknown): Promise<Got<D>> {
  try {
    const r = await fetch(path, {
      method,
      headers: { authorization: `Bearer ${token}`, 'x-tenant': tenant, ...(body ? { 'content-type': 'application/json' } : {}) },
      ...(body ? { body: JSON.stringify(body) } : {}),
    });
    const j = await r.json().catch(() => null);
    if (!r.ok) return { state: 'error', message: (j as { code?: string } | null)?.code ?? String(r.status) };
    // A body that is not a JSON document (a page served in its place) is an error, never data.
    if (j === null || typeof j !== 'object') return { state: 'error', message: String(r.status) };
    return { state: 'ok', data: j as D };
  } catch (e) {
    return { state: 'error', message: e instanceof Error ? e.message : String(e) };
  }
}

/** The tenant's documents (the fixtures build: the fixture, with the tab's draft when one was saved). */
export async function loadOverlays(token: string, tenant: string): Promise<Got<Overlays>> {
  if (FIXTURES) {
    const got = await fixture<Overlays>('screen-overlays');
    const saved = sessionStorage.getItem(draftKey(tenant));
    if (got.state === 'ok' && saved) got.data = { ...got.data, draft: JSON.parse(saved) as Doc };
    return got;
  }
  if (!LIVE) return { state: 'not-connected' };
  return call<Overlays>(token, tenant, 'GET', OVERLAYS);
}

/** One screen's texts, elements and preview for a role (`''`: every role) and platform. */
export async function loadScreen(token: string, tenant: string, route: string, role: string, platform: string, locale: string): Promise<Got<Screen>> {
  if (FIXTURES) return fixture<Screen>(`screen-${route}`);
  if (!LIVE) return { state: 'not-connected' };
  const q = new URLSearchParams({ ...(role ? { roles: role } : {}), platform, locale });
  return call<Screen>(token, tenant, 'GET', `${OVERLAYS}/${encodeURIComponent(route)}?${q}`);
}

/** Saves the whole draft at `version`; the documents after the save. */
export async function saveDraft(token: string, tenant: string, o: Overlays, draft: Doc): Promise<Got<Overlays>> {
  if (FIXTURES) {
    sessionStorage.setItem(draftKey(tenant), JSON.stringify(draft));
    return { state: 'ok', data: { ...o, draft, version: o.version + 1 } };
  }
  return call<Overlays>(token, tenant, 'PUT', `${OVERLAYS}/draft`, { version: o.version, draft });
}

/** Every filter the entity's list may take, and those it may not with why (ADR 039); for the settings' editors. */
export const CATALOGUE = '/v1/filter-catalogue';
export async function loadCatalogue(token: string, tenant: string, entity: string, locale: string): Promise<Got<Catalogue>> {
  if (FIXTURES) return fixture<Catalogue>(`filter-catalogue.${entity}`);
  if (!LIVE) return { state: 'not-connected' };
  return call<Catalogue>(token, tenant, 'GET', `${CATALOGUE}/${encodeURIComponent(entity)}?${new URLSearchParams({ locale })}`);
}

/** What a filter on `field` would cost on the agency's own data: fine, slow or refused; null when the list takes it. */
export async function loadCost(token: string, tenant: string, entity: string, field: string): Promise<Got<{ cost: Cost }>> {
  if (FIXTURES) {
    const got = await fixture<Record<string, Cost>>(`filter-cost.${entity}`);
    return got.state === 'ok' ? { state: 'ok', data: { cost: field in got.data ? got.data[field] : 'fine' } } : got;
  }
  return call<{ cost: Cost }>(token, tenant, 'GET', `${CATALOGUE}/${encodeURIComponent(entity)}/cost?${new URLSearchParams({ field })}`);
}

/** The values of `field` that `find` matches (`GET /v1/records/{entity}/values`): one page, `more` if it goes on. */
export async function loadValues(token: string, tenant: string, entity: string, field: string): Promise<Got<{ values: Value[]; more: boolean }>> {
  if (FIXTURES) {
    // a field the fixture lacks is one the list does not take yet, as the server answers it
    const got = await fixture<Record<string, Value[]>>(`filter-values.${entity}`);
    if (got.state !== 'ok') return got;
    const values = got.data[field];
    return values ? { state: 'ok', data: { values, more: false } } : { state: 'error', message: 'list.not_filterable' };
  }
  const q = new URLSearchParams({ field });
  return call<{ values: Value[]; more: boolean }>(token, tenant, 'GET', `/v1/records/${encodeURIComponent(entity)}/values?${q}`);
}

export const blank = emptyDoc;
