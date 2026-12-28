// f-bo-list-tools part 1: a list's own controls kept for the session (table@2 `remember: session`). What the reader set
// on a list (search, filters, sort, page, view) comes back when they return to that page in the same tab, per tenant,
// person, page and list; another person in the tab, another tenant or another page starts fresh. Kept in the tab's
// sessionStorage (gone when the tab closes) and forgotten at sign-out (`forgetRemembered`, called by `signOut`).
// Only control values are kept, never a record: what the list then shows is read again and checked by the server.

/** Every key this store writes starts with this, so sign-out can forget them all. */
export const REMEMBER_PREFIX = 's4.remember.';

type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem' | 'key' | 'length'>;

/** The tab's sessionStorage, or nothing where there is none (native) or it is refused. */
export function tabStore(): Store | undefined {
  try {
    return (globalThis as { sessionStorage?: Store }).sessionStorage;
  } catch {
    return undefined;
  }
}

/** The values one list keeps (control name to value). */
export type Remembered = Record<string, string>;

/** A list's memory on one page: read what it kept, write what it shows now (null forgets it). */
export type ListMemory = { read(list: string): Remembered | null; write(list: string, v: Remembered | null): void };

/** Who the person is, for the key: the token's subject when the token is a JWT, else its roles (the spike's mock). */
export function principalOf(token: string | undefined, roles: readonly string[]): string {
  const part = token?.split('.')[1];
  if (part) {
    try {
      const json = JSON.parse(atob(part.replace(/-/g, '+').replace(/_/g, '/')));
      if (typeof json?.sub === 'string' && json.sub) return `sub:${json.sub}`;
    } catch {
      // not a JWT: fall through
    }
  }
  return `roles:${[...roles].sort().join('+')}`;
}

const keyOf = (tenant: string, who: string, page: string, list: string) =>
  REMEMBER_PREFIX + [tenant, who, page, list].map(encodeURIComponent).join('.');

/** The memory of one page's lists for this tenant and person; a store that refuses (a private window) keeps nothing. */
export function listMemory(store: Store | undefined, tenant: string, who: string, page: string): ListMemory {
  return {
    read(list) {
      try {
        const raw = store?.getItem(keyOf(tenant, who, page, list));
        const v = raw ? JSON.parse(raw) : null;
        if (!v || typeof v !== 'object' || Array.isArray(v)) return null;
        return Object.fromEntries(Object.entries(v).filter(([, x]) => typeof x === 'string')) as Remembered;
      } catch {
        return null;
      }
    },
    write(list, v) {
      try {
        const k = keyOf(tenant, who, page, list);
        const kept = v && Object.fromEntries(Object.entries(v).filter(([, x]) => x !== ''));
        if (!kept || !Object.keys(kept).length) store?.removeItem(k);
        else store?.setItem(k, JSON.stringify(kept));
      } catch {
        // storage refused: the list keeps its values for this visit only
      }
    },
  };
}

/** Sign-out: forget every list's kept values in this tab. */
export function forgetRemembered(store: Partial<Store> | undefined): void {
  try {
    if (!store?.key || !store.removeItem) return;
    const keys: string[] = [];
    for (let i = 0; i < (store.length ?? 0); i++) {
      const k = store.key(i);
      if (k?.startsWith(REMEMBER_PREFIX)) keys.push(k);
    }
    for (const k of keys) store.removeItem(k);
  } catch {
    // storage refused: nothing was kept
  }
}

/** A kept list's key: its node id and, when the route narrows it (a page's record, `filter_from`, `args`), those
 *  arguments, sorted: the list of one record is kept apart from the same list of another (rev8 #51 NIT 3). */
export function rememberKey(id: string, args: Record<string, string> | null): string {
  const named = Object.entries(args ?? {}).filter(([, v]) => v !== '').sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
  return named.length ? `${id}?${named.map(([k, v]) => `${k}=${v}`).join('&')}` : id;
}

/** G-PCW-25: every list a filter control (a filter-panel@1, a filter-bar@1) that targets `id` sets its filter on,
 *  `id` included; none when no control targets it. A kept filter is given back to all of them, so the control,
 *  which reads its first target, and every list it narrows agree after a reload. */
export function filterTargets(root: unknown, id: string): string[] {
  const out = new Set<string>();
  const visit = (n: any) => {
    if (!n || typeof n !== 'object') return;
    if (Array.isArray(n)) return n.forEach(visit);
    // only a filter control: saved views and a bulk bar target lists too, and a view's filter is not kept (rev6 #206)
    const t = n.type === 'block' && /^filter-(bar|panel)@/.test(n.block ?? '') ? n.props?.targets : undefined;
    if (Array.isArray(t) && t.includes(id)) for (const x of t) if (typeof x === 'string') out.add(x);
    for (const v of Object.values(n)) if (v && typeof v === 'object') visit(v);
  };
  visit(root);
  return [...out];
}
