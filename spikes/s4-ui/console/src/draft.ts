import { useCallback, useEffect, useRef, useState } from 'react';
import { FIXTURES } from './source';

/** The tenant's pending changes: key → its new tenant value (`null`: remove the tenant value, back to inherited). */
export type Draft = Readonly<Record<string, unknown>>;

/**
 * The draft (bo-config-drafts, crates/server/src/settings_drafts.rs): in the product build the server's, read with
 * `GET /v1/settings/draft` and saved whole with `PUT` on the settings version the server holds (publishing from the
 * review page comes next, through `POST /v1/settings/draft/publish`). Only settings keys reach it: the
 * other editing pages (look, modules, messages) are not connected, so nothing else can be drafted there. The fixtures
 * build keeps the draft in the tab (sessionStorage), so the pages can be built and tested against the planned behaviour.
 */
export const DRAFT_ENDPOINT = 'GET /v1/settings/draft';

// absent: this server has no draft route (a 404, or an answer that is not the draft's)
type Server = { state: 'loading' } | { state: 'absent' } | { state: 'ok'; base: number } | { state: 'error'; message: string; status?: number; code?: string };

async function call(method: string, path: string, token: string | undefined, tenant: string, body?: unknown) {
  const headers: Record<string, string> = {};
  if (token) headers.authorization = `Bearer ${token}`;
  if (tenant) headers['x-tenant'] = tenant;
  if (body !== undefined) headers['content-type'] = 'application/json';
  const res = await fetch(path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  const j = await res.json().catch(() => null);
  if (res.ok && (j === null || typeof j !== 'object')) throw Object.assign(new Error('not JSON'), { status: 404 });
  if (!res.ok) throw Object.assign(new Error(`${res.status}`), { status: res.status, code: j?.code as string | undefined });
  return j;
}
/** What failed, for `failed()` in pages/state.tsx: the status, and the server's reason when it gave one. */
const why = (e: unknown) => ({ state: 'error' as const, message: e instanceof Error ? e.message : String(e), status: (e as { status?: number }).status, code: (e as { code?: string }).code });

const storeKey = (tenant: string) => `console.draft.${tenant}`;
const outKey = (tenant: string) => `console.left-out.${tenant}`;

function read<V>(key: string, empty: V): V {
  try {
    return JSON.parse(sessionStorage.getItem(key) ?? 'null') ?? empty;
  } catch {
    return empty;
  }
}
const keep = (key: string, value: unknown) => {
  try {
    sessionStorage.setItem(key, JSON.stringify(value));
  } catch {
    // storage refused: it lives in this page only
  }
};

export function useDraft(tenant: string, token?: string) {
  const [draft, setDraft] = useState<Draft>(() => (FIXTURES ? read<Draft>(storeKey(tenant), {}) : {}));
  // the changes left out of the next publish, kept for later: beside the draft, so they stay left out across pages
  const [out, setOutState] = useState<readonly string[]>(() => read<string[]>(outKey(tenant), []));
  const [server, setServer] = useState<Server>({ state: 'loading' });
  // the last save the server refused (stale, a value it does not take), for the agency it was refused in: said on
  // that agency's page until a save goes through
  const [refused, setRefused] = useState<{ tenant: string; why: ReturnType<typeof why> } | null>(null);
  const setRefusal = useCallback((w: ReturnType<typeof why> | null) => setRefused(w && { tenant, why: w }), [tenant]);
  const refusal = refused?.tenant === tenant ? refused.why : null;
  // per agency: the draft as last saved and the version the server holds. A call still running for one agency can
  // only ever write its own entry, never the one of the agency shown next
  const drafts = useRef<Record<string, Draft>>({});
  const bases = useRef<Record<string, number>>({});
  const held = (t: string) => drafts.current[t] ?? (FIXTURES ? read<Draft>(storeKey(t), {}) : {});
  const [forTenant, setForTenant] = useState(tenant);
  // the agency shown now: an answer that arrives for another one is dropped, never shown nor saved here
  const shown = useRef(tenant);
  shown.current = tenant;
  if (forTenant !== tenant) {
    setForTenant(tenant);
    // shown at once, not the last agency's draft while this one's loads
    setDraft(FIXTURES ? read<Draft>(storeKey(tenant), {}) : {});
    setOutState(read<string[]>(outKey(tenant), []));
    if (!FIXTURES) setServer({ state: 'loading' });
  }
  const reload = useCallback(async () => {
    if (FIXTURES) return;
    try {
      const doc = await call('GET', '/v1/settings/draft', token, tenant);
      if (shown.current !== tenant) return;
      if (typeof doc.version !== 'number') throw Object.assign(new Error('no version'), { status: 404 });
      // the server saves a draft only on the version it holds now: a draft based on an older one is saved on it
      bases.current[tenant] = doc.version;
      drafts.current[tenant] = doc.draft?.changes ?? {};
      setDraft(drafts.current[tenant]);
      setServer({ state: 'ok', base: doc.version });
    } catch (e) {
      if (shown.current !== tenant) return;
      const w = why(e);
      setServer(w.status === 404 ? { state: 'absent' } : w);
    }
  }, [token, tenant]);
  useEffect(() => {
    if (FIXTURES) return;
    setServer({ state: 'loading' });
    void reload();
  }, [reload]);
  const setOut = useCallback(
    (keys: readonly string[]) => {
      setOutState(keys);
      keep(outKey(tenant), keys);
    },
    [tenant],
  );
  // saves run one after the other, each with the whole draft as it is then
  const queue = useRef(Promise.resolve());
  const save = useCallback(
    (next: Draft) => {
      queue.current = queue.current.then(async () => {
        try {
          // the server keeps no empty draft: the last change taken out discards it
          if (Object.keys(next).length) await call('PUT', '/v1/settings/draft', token, tenant, { base_version: bases.current[tenant] ?? 0, changes: next });
          else await call('DELETE', '/v1/settings/draft', token, tenant);
          setRefusal(null);
        } catch (e) {
          if (shown.current !== tenant) return;
          // refused or out of date: show the server's draft again, on the version it now holds, and why
          setRefusal(why(e));
          await reload();
        }
      });
      return queue.current;
    },
    [token, tenant, reload],
  );
  /** Puts `value` in the draft for `key`; `undefined` drops the key from the draft (the live value stays). */
  const set = useCallback(
    (key: string, value: unknown) => {
      const connected = FIXTURES || server.state === 'ok';
      if (!connected) return;
      const next = { ...held(tenant) };
      if (value === undefined) delete next[key];
      else next[key] = value;
      drafts.current[tenant] = next;
      setDraft(next);
      if (FIXTURES) keep(storeKey(tenant), next);
      else void save(next);
      // a change taken out of the draft takes its left-out mark with it: a new change to that key is listed again
      if (value === undefined)
        setOutState((o) => {
          if (!o.includes(key)) return o;
          const rest = o.filter((k) => k !== key);
          keep(outKey(tenant), rest);
          return rest;
        });
    },
    [tenant, server.state, save],
  );
  const connected = FIXTURES || server.state === 'ok';
  return { connected, server, refusal, draft, set, out, setOut };
}
