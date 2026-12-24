// The session of the usager app in a browser (the Expo web export the server serves under /app/native/). A `.web.ts`
// file: it reads the address bar and the tab's storage, which only a browser has (session.ts is the device's).
//
// A sign-in link carries the selection in the query (`?tenant=..&roles=..&client=..&locale=..`, as the web app's) and
// the token in the fragment (`#token=<t>&to=<route>`, takeToken: it never reaches a server and leaves the address bar
// at once; kept only when the server's settings allow sign-in links, sessionReady). Both are kept for the tab's life
// in sessionStorage and removed from the address before the router reads it, so the router sees only app routes, and a
// reload or a deep link in the same tab signs in again from storage.
// The documents are the export's own files, under its base URL; the API is the page's own origin (/v1).
import { parseHash, readLink, readSelection, signOut, takeToken, TOKEN_KEY, type Loc, type Selection } from '@s4/runtime/host';
import { linkToKeep, loadSettings, signInFirst } from '../../../web/src/signin.ts';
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

type Prepared = { sel: Selection; link: string | null; asked?: string };
let prepared: Prepared | null = null;
let ready: Promise<Session> | null = null;

/** Before the router reads the address (boot.web.ts): the selection and a sign-in link's token are read, and the
 *  address keeps only an app route. The link's token is held here, not kept: sessionReady keeps it only when the
 *  server's settings allow sign-in links (GA22). */
export function prepareSession(): Prepared {
  if (prepared) return prepared;
  const link = readLink(window.location.hash)?.token ?? null;
  takeToken(window, { links: false });
  const search = window.location.search;
  const params = new URLSearchParams(search);
  let sel: Selection;
  const asked = params.get('locale') ?? undefined;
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
  prepared = { sel, link, asked };
  return prepared;
}

/** The session, once the browser sign-in has run (f-phone-app-signin): the server's settings (`<base>/signin.json`);
 *  a link's token kept if they allow links; then, with no token, a sign-in at the identity provider as the web app's
 *  (web/src/signin.ts: the provider sends the person back to the web app, which hands them on here with the token).
 *  Never settles while the tab is on its way to the provider. */
export function sessionReady(): Promise<Session> {
  if (ready) return ready;
  const { sel, link, asked } = prepareSession();
  ready = loadSettings(window, `${BASE}/signin.json`).then(async (s) => {
    const kept = linkToKeep(s, link);
    if (kept) {
      try {
        window.sessionStorage.setItem(TOKEN_KEY, kept);
      } catch {
        // storage refused (a private window): this page signs in without it
      }
    }
    const boot = await signInFirst(window, s.signIn, false);
    if (boot.kind === 'leaving') return new Promise<Session>(() => {});
    const token = takeToken(window, { links: false }) ?? kept ?? undefined;
    // G105: signing out forgets the tab's token and selection, then leaves for the end-session page or the app's start
    return { base: BASE, sel: { ...sel, token }, asked, signOut: (end?: string) => signOut(window, end, [SEL_KEY], `${BASE}/`) };
  });
  return ready;
}

type HashRouteFn = (l: Loc, replace: boolean) => void;
let follow: HashRouteFn | null = null;
let pending: Loc | null = null;

/** A hash route set another way than a click (a script, an old bookmark): taken out of the address in place, before
 *  the router sees the history move (a hash entry is not a path it can read, and it rewrites the address from it).
 *  Installed once by prepareSession, so ahead of the router's own listener. */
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
