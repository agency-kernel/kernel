import { useCallback, useState } from 'react';
import { FIXTURES } from './source';

/** The tenant's pending changes: key → its new tenant value (`null`: remove the tenant value, back to inherited). */
export type Draft = Readonly<Record<string, unknown>>;

/**
 * The draft endpoint (`GET`/`PUT`/`DELETE /v1/settings/draft`, bo-config-drafts) is on main, but this console does not
 * use it yet, so the product build cannot keep a draft and shows every control read-only; the fixtures build keeps the
 * draft in the tab (sessionStorage), so the pages can be built and tested against the planned behaviour.
 */
export const DRAFT_CONNECTED = FIXTURES;
/** The endpoint a read-only page names. */
export const DRAFT_ENDPOINT = 'GET /v1/settings/draft';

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

export function useDraft(tenant: string) {
  const [draft, setDraft] = useState<Draft>(() => (DRAFT_CONNECTED ? read<Draft>(storeKey(tenant), {}) : {}));
  // the changes left out of the next publish, kept for later: beside the draft, so they stay left out across pages
  const [out, setOutState] = useState<readonly string[]>(() => read<string[]>(outKey(tenant), []));
  const [forTenant, setForTenant] = useState(tenant);
  if (forTenant !== tenant) {
    setForTenant(tenant);
    setDraft(DRAFT_CONNECTED ? read<Draft>(storeKey(tenant), {}) : {});
    setOutState(read<string[]>(outKey(tenant), []));
  }
  const setOut = useCallback(
    (keys: readonly string[]) => {
      setOutState(keys);
      keep(outKey(tenant), keys);
    },
    [tenant],
  );
  /** Puts `value` in the draft for `key`; `undefined` drops the key from the draft (the live value stays). */
  const set = useCallback(
    (key: string, value: unknown) => {
      if (!DRAFT_CONNECTED) return;
      setDraft((d) => {
        const next = { ...d };
        if (value === undefined) delete next[key];
        else next[key] = value;
        keep(storeKey(tenant), next);
        return next;
      });
      // a change taken out of the draft takes its left-out mark with it: a new change to that key is listed again
      if (value === undefined)
        setOutState((o) => {
          if (!o.includes(key)) return o;
          const rest = o.filter((k) => k !== key);
          keep(outKey(tenant), rest);
          return rest;
        });
    },
    [tenant],
  );
  return { connected: DRAFT_CONNECTED, draft, set, out, setOut };
}
