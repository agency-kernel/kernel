import { FIXTURES } from '../source';
import { emptyDoc, type Doc, type Overlays, type Screen } from './model';

/**
 * The Screens endpoints (ADR 030; kernel rows bo-screen-texts and bo-screen-overlays). `LIVE` turns true once they are
 * on kernel main: until then the product build shows the page as not connected. The fixtures build reads
 * `fixtures/*.json` (the endpoints' shapes) and keeps the draft in the tab's sessionStorage.
 */
export const LIVE = false;
export const OVERLAYS = '/v1/screen-overlays';

export type Got<D> = { state: 'not-connected' } | { state: 'loading' } | { state: 'error'; message: string } | { state: 'ok'; data: D };

const files: Record<string, () => Promise<unknown>> = FIXTURES ? import.meta.glob('./fixtures/*.json', { import: 'default' }) : {};
const draftKey = (tenant: string) => `console.screens.draft.${tenant}`;

async function fixture<D>(name: string): Promise<Got<D>> {
  const f = files[`./fixtures/${name}.json`];
  return f ? { state: 'ok', data: (await f()) as D } : { state: 'error', message: `no fixture ${name}` };
}

async function call<D>(token: string, method: string, path: string, body?: unknown): Promise<Got<D>> {
  try {
    const r = await fetch(path, {
      method,
      headers: { authorization: `Bearer ${token}`, ...(body ? { 'content-type': 'application/json' } : {}) },
      ...(body ? { body: JSON.stringify(body) } : {}),
    });
    const j = await r.json().catch(() => null);
    if (!r.ok) return { state: 'error', message: (j as { code?: string } | null)?.code ?? String(r.status) };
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
  return call<Overlays>(token, 'GET', OVERLAYS);
}

/** One screen's texts, elements and preview for a role (`''`: every role) and platform. */
export async function loadScreen(token: string, route: string, role: string, platform: string, locale: string): Promise<Got<Screen>> {
  if (FIXTURES) return fixture<Screen>(`screen-${route}`);
  if (!LIVE) return { state: 'not-connected' };
  const q = new URLSearchParams({ ...(role ? { roles: role } : {}), platform, locale });
  return call<Screen>(token, 'GET', `${OVERLAYS}/${encodeURIComponent(route)}?${q}`);
}

/** Saves the whole draft at `version`; the documents after the save. */
export async function saveDraft(token: string, tenant: string, o: Overlays, draft: Doc): Promise<Got<Overlays>> {
  if (FIXTURES) {
    sessionStorage.setItem(draftKey(tenant), JSON.stringify(draft));
    return { state: 'ok', data: { ...o, draft, version: o.version + 1 } };
  }
  return call<Overlays>(token, 'PUT', `${OVERLAYS}/draft`, { version: o.version, draft });
}

export const blank = emptyDoc;
