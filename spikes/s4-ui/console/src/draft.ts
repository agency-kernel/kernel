import { useCallback, useEffect, useRef, useState } from 'react';
import { FIXTURES } from './source';

/** The tenant's pending changes: key → its new tenant value (`null`: remove the tenant value, back to inherited). */
export type Draft = Readonly<Record<string, unknown>>;

/**
 * The draft (bo-config-drafts, crates/server/src/settings_drafts.rs): in the product build the server's, read with
 * `GET /v1/settings/draft` and saved whole with `PUT` on the settings version it was based on; published with
 * `POST /v1/settings/draft/publish` and restored with `POST /v1/settings/restore`. Only settings keys reach it: the
 * theme page drafts the setting `brand.palette`, like any other. The fixtures
 * build keeps the draft in the tab (sessionStorage), so the pages can be built and tested against the planned behaviour.
 */
export const DRAFT_ENDPOINT = 'GET /v1/settings/draft';

// absent: this server has no draft route (a 404, or an answer that is not the draft's)
type Server = { state: 'loading' } | { state: 'absent' } | { state: 'ok'; base: number } | { state: 'error'; message: string; status?: number; code?: string };

export async function call(method: string, path: string, token: string | undefined, tenant: string, body?: unknown) {
  const headers: Record<string, string> = {};
  if (token) headers.authorization = `Bearer ${token}`;
  if (tenant) headers['x-tenant'] = tenant;
  if (body !== undefined) headers['content-type'] = 'application/json';
  const res = await fetch(path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  // a removal answers nothing (`DELETE /v1/settings/secrets/{name}`)
  if (res.status === 204) return null;
  const j = await res.json().catch(() => null);
  if (res.ok && (j === null || typeof j !== 'object')) throw Object.assign(new Error('not JSON'), { status: 404 });
  if (!res.ok) throw Object.assign(new Error(`${res.status}`), { status: res.status, code: j?.code as string | undefined, params: j?.params as Record<string, unknown> | undefined });
  return j;
}
/** What failed, for `failed()` in pages/state.tsx: the status, and the server's reason when it gave one. */
export const why = (e: unknown) => ({ state: 'error' as const, message: e instanceof Error ? e.message : String(e), status: (e as { status?: number }).status, code: (e as { code?: string }).code, params: (e as { params?: Record<string, unknown> }).params });

/** A refused save; `key`: the one setting it was about, when it was saved alone. */
export type Refusal = ReturnType<typeof why> & { key?: string };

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
  const [refused, setRefused] = useState<{ tenant: string; why: Refusal } | null>(null);
  const setRefusal = useCallback((w: Refusal | null) => setRefused(w && { tenant, why: w }), [tenant]);
  const refusal = refused?.tenant === tenant ? refused.why : null;
  // per agency: the draft as last saved and the version the server holds. A call still running for one agency can
  // only ever write its own entry, never the one of the agency shown next
  const drafts = useRef<Record<string, Draft>>({});
  const bases = useRef<Record<string, number>>({});
  const held = (t: string) => drafts.current[t] ?? (FIXTURES ? read<Draft>(storeKey(t), {}) : {});
  // a publish or a restore made a new version: pages that read the versions ask again
  const [published, setPublished] = useState(0);
  // the draft as the server last took it (the tab's in the fixtures build): a page whose answer the server works out
  // from its stored draft (the automations' burst) reads again once a change is there
  const [saved, setSaved] = useState<Draft>({});
  // the agencies with a publish or a restore running: one at a time each, whatever the button does
  const running = useRef(new Set<string>());
  const [busy, setBusy] = useState<readonly string[]>([]);
  const start = (t: string) => {
    if (running.current.has(t)) return false;
    running.current.add(t);
    setBusy([...running.current]);
    return true;
  };
  const end = (t: string) => {
    running.current.delete(t);
    setBusy([...running.current]);
  };
  const [forTenant, setForTenant] = useState(tenant);
  // the agency shown now: an answer that arrives for another one is dropped, never shown nor saved here
  const shown = useRef(tenant);
  shown.current = tenant;
  if (forTenant !== tenant) {
    setForTenant(tenant);
    // shown at once, not the last agency's draft while this one's loads
    setDraft(FIXTURES ? read<Draft>(storeKey(tenant), {}) : {});
    setOutState(read<string[]>(outKey(tenant), []));
    setSaved({});
    if (!FIXTURES) setServer({ state: 'loading' });
  }
  // `before`: the draft as it was when what needs the reload began. A change made since is not shown over: its own save
  // is on its way, on the version read here
  const reload = useCallback(async (before: Draft | undefined = drafts.current[tenant]) => {
    if (FIXTURES) return;
    try {
      const doc = await call('GET', '/v1/settings/draft', token, tenant);
      if (shown.current !== tenant) return;
      if (typeof doc.version !== 'number') throw Object.assign(new Error('no version'), { status: 404 });
      // the server saves a draft only on the version it holds now: a draft based on an older one is saved on it
      bases.current[tenant] = doc.version;
      if (drafts.current[tenant] === before) {
        drafts.current[tenant] = doc.draft?.changes ?? {};
        setDraft(drafts.current[tenant]);
      }
      setSaved(doc.draft?.changes ?? {});
      setServer({ state: 'ok', base: doc.version });
    } catch (e) {
      if (shown.current !== tenant) return;
      const w = why(e);
      setServer(w.status === 404 ? { state: 'absent' } : w);
    }
  }, [token, tenant]);
  useEffect(() => {
    // the platform's pages show no agency: there is no draft to read, and the agency route would refuse the operator
    if (FIXTURES || !tenant) return;
    setServer({ state: 'loading' });
    void reload();
  }, [reload, tenant]);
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
          if (shown.current === tenant) setSaved(next);
          // not the refusal of a list saved alone: this save is not its answer
          setRefused((r) => (r?.why.key ? r : null));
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
      if (FIXTURES) {
        keep(storeKey(tenant), next);
        setSaved(next);
      } else void save(next);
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
  /**
   * Publishes the draft but `keep`, the changes left out. The server publishes its whole draft, so the rest is saved
   * first, on the version the server holds (a draft based on an older one could not publish); the changes left out
   * come back as the next draft. If the publish is refused, the whole draft is put back. Answers the new version, and
   * `lost` when it is live but the changes left out could not be put back; or why it failed.
   */
  const publishNow = useCallback(
    async (reason: string, keep_: readonly string[]): Promise<{ version: number; lost?: ReturnType<typeof why> } | ReturnType<typeof why>> => {
      await queue.current;
      const all = held(tenant);
      const kept = Object.fromEntries(Object.entries(all).filter(([k]) => keep_.includes(k)));
      const sent = Object.fromEntries(Object.entries(all).filter(([k]) => !keep_.includes(k)));
      let version: number;
      try {
        await call('PUT', '/v1/settings/draft', token, tenant, { base_version: bases.current[tenant] ?? 0, changes: sent });
        version = (await call('POST', '/v1/settings/draft/publish', token, tenant, { reason })).version;
        // this agency's entry only: the agency shown may be another one by now
        bases.current[tenant] = version;
      } catch (e) {
        // not published: the server's draft is the whole draft again, left-out changes included
        if (Object.keys(kept).length) await call('PUT', '/v1/settings/draft', token, tenant, { base_version: bases.current[tenant] ?? 0, changes: all }).catch(() => undefined);
        await reload();
        return why(e);
      }
      let lost: ReturnType<typeof why> | undefined;
      if (Object.keys(kept).length)
        try {
          await call('PUT', '/v1/settings/draft', token, tenant, { base_version: version, changes: kept });
        } catch (e) {
          lost = why(e);
        }
      await reload();
      setPublished((n) => n + 1);
      return { version, lost };
    },
    [token, tenant, reload],
  );
  /** Publishes again what `version` held, as a new version; the draft stays. */
  const restoreNow = useCallback(
    async (version: number, reason: string): Promise<{ version: number } | ReturnType<typeof why>> => {
      try {
        const r = await call('POST', '/v1/settings/restore', token, tenant, { version, reason });
        await reload();
        setPublished((n) => n + 1);
        return { version: r.version };
      } catch (e) {
        return why(e);
      }
    },
    [token, tenant, reload],
  );
  /**
   * Saves one setting at once, outside the draft: a value to be confirmed by name (ADR 041) is taken only with the
   * names the admin said yes to, which a draft cannot carry. It takes its turn among the draft's saves: one still
   * running is answered first, one made meanwhile goes out after, on the version this made. A change to the same key
   * waiting in the draft is taken out of it: published later, it would undo what was just confirmed. Answers the version it made, null when it was refused.
   */
  const confirmNow = async (key: string, value: readonly string[], confirmed: readonly string[], version: number): Promise<number | null> => {
    if (!start(tenant)) return null;
    let made: number | null = null;
    queue.current = queue.current.then(async () => {
      const before = drafts.current[tenant];
      try {
        made = (await call('PUT', '/v1/settings', token, tenant, { version, values: { [key]: value }, confirmed: { [key]: confirmed } })).version as number;
        bases.current[tenant] = made;
        if (shown.current === tenant) setRefusal(null);
      } catch (e) {
        if (shown.current !== tenant) return;
        setRefusal({ ...why(e), key });
        await reload(before);
      }
    });
    await queue.current;
    if (made !== null && key in held(tenant)) {
      const { [key]: _, ...rest } = held(tenant);
      drafts.current[tenant] = rest;
      if (shown.current === tenant) setDraft(rest);
      await save(rest);
    }
    // saved, or refused because someone else published: either way the page reads what is live
    setPublished((n) => n + 1);
    end(tenant);
    return made;
  };
  /** The refusal of `key` is answered: the admin ticks again or gives up. */
  const heard = (key: string) => setRefused((r) => (r?.why.key === key ? null : r));
  /** One publish or restore at a time per agency: a second one while the first runs does nothing (null). */
  const publish = async (reason: string, keep_: readonly string[]) => {
    if (!start(tenant)) return null;
    try {
      return await publishNow(reason, keep_);
    } finally {
      end(tenant);
    }
  };
  const restore = async (version: number, reason: string) => {
    if (!start(tenant)) return null;
    try {
      return await restoreNow(version, reason);
    } finally {
      end(tenant);
    }
  };
  const connected = FIXTURES || server.state === 'ok';
  return { connected, server, refusal, draft, set, out, setOut, publish, restore, confirmNow, heard, published, saved, busy: busy.includes(tenant) };
}
