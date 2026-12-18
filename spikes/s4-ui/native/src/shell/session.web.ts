// The session of the usager app in a browser (the Expo web export the server serves under /app/native/). A `.web.ts`
// file: it reads the address bar and the tab's storage, which only a browser has (session.ts is the device's).
//
// A sign-in link carries the selection in the query (`?tenant=..&roles=..&client=..&locale=..`, as the web app's) and
// the token in the fragment (`#token=<t>&to=<route>`, takeToken: it never reaches a server and leaves the address bar
// at once). Both are kept for the tab's life in sessionStorage and removed from the address before the router reads
// it, so the router sees only app routes, and a reload or a deep link in the same tab signs in again from storage.
// The documents are the export's own files, under its base URL; the API is the page's own origin (/v1).
import './reset.css';
import { parseHash, readSelection, signOut, takeToken, type Loc, type Selection } from '@s4/runtime/host';
import { NATIVE_CLIENT, type Session } from './session.ts';
import { HOME, pathFor } from './routes.ts';

const SEL_KEY = 's4.native.selection';
const BASE = (process.env.EXPO_BASE_URL ?? '').replace(/\/$/, '');

function stored(): Selection | null {
  try {
    const v = window.sessionStorage.getItem(SEL_KEY);
    return v ? (JSON.parse(v) as Selection) : null;
  } catch {
    return null;
  }
}

function keep(sel: Selection) {
  try {
    window.sessionStorage.setItem(SEL_KEY, JSON.stringify(sel));
  } catch {
    // storage refused (a private window): the selection lives in this page only
  }
}

let started: Session | null = null;

export function startSession(): Session {
  if (started) return started;
  const token = takeToken(window);
  const search = window.location.search;
  const params = new URLSearchParams(search);
  let sel: Selection;
  if (params.has('tenant')) {
    sel = readSelection(search);
    if (!params.has('client')) sel.client = NATIVE_CLIENT;
    keep(sel);
  } else {
    sel = stored() ?? { ...readSelection(''), client: NATIVE_CLIENT };
  }
  // the route a sign-in link opens (`to=`, left as a hash by takeToken) becomes the router's path
  const hash = window.location.hash;
  const path = hash.startsWith('#/') ? `${BASE}${pathFor(parseHash(hash, HOME))}` : window.location.pathname;
  if (path !== window.location.pathname || search || hash) window.history.replaceState(null, '', path);
  installHashBridge();
  // G105: signing out forgets the tab's token and selection, then leaves for the end-session page or the app's start
  started = { base: BASE, sel: { ...sel, token }, signOut: (end) => signOut(window, end, [SEL_KEY], `${BASE}/`) };
  return started;
}

type HashRouteFn = (l: Loc, replace: boolean) => void;
let follow: HashRouteFn | null = null;
let pending: Loc | null = null;

/** A hash route set another way than a click (a script, an old bookmark): taken out of the address in place, before
 *  the router sees the history move (a hash entry is not a path it can read, and it rewrites the address from it).
 *  Installed once by startSession, so ahead of the router's own listener. */
function installHashBridge() {
  const take = (e: Event) => {
    const h = window.location.hash;
    if (!h.startsWith('#/')) return;
    e.stopImmediatePropagation();
    window.history.replaceState(window.history.state, '', `${window.location.pathname}${window.location.search}`);
    const l = parseHash(h, HOME);
    if (follow) follow(l, true);
    else pending = l;
  };
  window.addEventListener('popstate', take);
  window.addEventListener('hashchange', take);
}

/** Blocks link to document routes with hash hrefs (`#/page.x?a=b`, the renderers' shared link form); in the router
 *  app such a link opens the route's path instead. A click on one is taken before the browser follows it (no hash
 *  entry is made); a hash set another way is turned into the path in place (installHashBridge). `fn` gets the route
 *  and whether it replaces the current entry. */
export function onHashRoute(fn: HashRouteFn): () => void {
  const click = (e: MouseEvent) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    const a = (e.target as Element | null)?.closest?.('a');
    const href = a?.getAttribute('href');
    if (!a || !href?.startsWith('#/') || (a.getAttribute('target') ?? '_self') !== '_self') return;
    e.preventDefault();
    fn(parseHash(href, HOME), false);
  };
  document.addEventListener('click', click, true);
  follow = fn;
  if (pending) {
    const l = pending;
    pending = null;
    fn(l, true);
  }
  return () => {
    document.removeEventListener('click', click, true);
    if (follow === fn) follow = null;
  };
}
