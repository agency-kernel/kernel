import { useCallback, useState } from 'react';
import { FIXTURES } from './source';

/** The tenant's pending changes: key → its new tenant value (`null`: remove the tenant value, back to inherited). */
export type Draft = Readonly<Record<string, unknown>>;

/**
 * The draft endpoint (`GET`/`PUT /v1/config/draft`) lands with bo-config-drafts. Until then the product build cannot
 * keep a draft, so it shows every control read-only; the fixtures build keeps the draft in the tab (sessionStorage),
 * so the pages can be built and tested against the planned behaviour.
 */
export const DRAFT_CONNECTED = FIXTURES;

const storeKey = (tenant: string) => `console.draft.${tenant}`;

function read(tenant: string): Draft {
  try {
    return JSON.parse(sessionStorage.getItem(storeKey(tenant)) ?? '{}') as Draft;
  } catch {
    return {};
  }
}

export function useDraft(tenant: string) {
  const [draft, setDraft] = useState<Draft>(() => (DRAFT_CONNECTED ? read(tenant) : {}));
  const [forTenant, setForTenant] = useState(tenant);
  if (forTenant !== tenant) {
    setForTenant(tenant);
    setDraft(DRAFT_CONNECTED ? read(tenant) : {});
  }
  /** Puts `value` in the draft for `key`; `undefined` drops the key from the draft (the live value stays). */
  const set = useCallback(
    (key: string, value: unknown) => {
      if (!DRAFT_CONNECTED) return;
      setDraft((d) => {
        const next = { ...d };
        if (value === undefined) delete next[key];
        else next[key] = value;
        try {
          sessionStorage.setItem(storeKey(tenant), JSON.stringify(next));
        } catch {
          // storage refused: the draft lives in this page only
        }
        return next;
      });
    },
    [tenant],
  );
  return { connected: DRAFT_CONNECTED, draft, set };
}
