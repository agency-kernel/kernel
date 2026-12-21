// The installable phone app (f-phone-app; measured in spikes/phone-app/RESULTS.md).
//
// A launch from the home screen opens the manifest's start address, `./?tenant=<t>`, in a new context: no sign-in link,
// no roles in the query. The selection (tenant, roles, client, locale) is not a secret (access is checked on the
// server, whatever documents the app reads), so the app keeps the last one on the device and uses it when the address
// gives no roles. The bearer token is NOT kept here: it stays in the tab's sessionStorage (runtime host, GA25), and
// keeping a sign-in across launches waits on the browser sign-in (f-phone-app-signin).
//
// The shell links the tenant's manifest (`theme/<tenant>/app.webmanifest`, compiler/src/install.ts) and registers
// the service worker (`sw.js`, web/public), both files of the app: the CSP (`default-src 'self'`) allows them.

export const SELECTION_KEY = 's4.web.selection';
const KEPT = ['tenant', 'roles', 'client', 'locale'] as const;

type Store = { get(key: string): string | null; set(key: string, value: string): void; remove(key: string): void };

/**
 * The query the app reads its selection from. An address with roles is a full selection: it is kept on the device and
 * used as it is. An address without roles takes the kept selection, unless it names another tenant than the kept one.
 */
export function selectionSearch(search: string, store: Store): string {
  const p = new URLSearchParams(search);
  if (p.get('roles')) {
    const kept = Object.fromEntries(KEPT.flatMap((k) => (p.get(k) ? [[k, p.get(k)!]] : [])));
    if (kept.tenant) store.set(SELECTION_KEY, JSON.stringify(kept));
    return search;
  }
  const kept = parse(store.get(SELECTION_KEY));
  if (!kept || (p.get('tenant') && p.get('tenant') !== kept.tenant)) return search;
  for (const k of KEPT) if (!p.get(k) && kept[k]) p.set(k, kept[k]);
  return `?${p.toString()}`;
}

function parse(v: string | null): Record<string, string> | null {
  if (!v) return null;
  try {
    const j = JSON.parse(v);
    if (!j || typeof j !== 'object' || typeof j.tenant !== 'string') return null;
    return Object.fromEntries(KEPT.flatMap((k) => (typeof j[k] === 'string' ? [[k, j[k]]] : [])));
  } catch {
    return null;
  }
}

/** The device's storage, or nothing where it is blocked (private mode): the selection then lasts the visit. */
export const deviceStore: Store = {
  get: (k) => {
    try {
      return window.localStorage.getItem(k);
    } catch {
      return null;
    }
  },
  set: (k, v) => {
    try {
      window.localStorage.setItem(k, v);
    } catch {
      // blocked: nothing kept
    }
  },
  remove: (k) => {
    try {
      window.localStorage.removeItem(k);
    } catch {
      // blocked: nothing was kept
    }
  },
};

/** Links the tenant's manifest and home-screen icon, and registers the service worker where the page may have one. */
export function installApp(tenant: string, doc: Document = document, nav: Navigator = navigator): void {
  if (!/^[a-z0-9][a-z0-9_-]*$/.test(tenant)) return;
  const link = (rel: string, href: string) => {
    const l = doc.createElement('link');
    l.rel = rel;
    l.href = href;
    doc.head.appendChild(l);
  };
  link('manifest', `./theme/${tenant}/app.webmanifest`);
  link('apple-touch-icon', `./theme/${tenant}/app-icon-192.png`);
  // only in a secure context (https, or localhost): elsewhere the browser has no service worker
  if ('serviceWorker' in nav) nav.serviceWorker.register('./sw.js', { scope: './' }).catch(() => undefined);
}
