// Browser sign-in at launch (f-browser-signin): before the app reads its selection and token, a tab with no token
// signs in at the identity provider (runtime/src/signin.ts, code flow with PKCE), with the settings `signin.json` gives
// (loadSettings). The app ships it as `{"token_links": true}` (web/public): no sign-in, and the token comes from a
// sign-in link, as before; the server answers that address with its own settings.
//
// - The provider's answer (?code&state) is checked against this tab's kept sign-in, traded for the token, kept in
//   sessionStorage (TOKEN_KEY) and removed from the address, which goes back to the one the app was opened at.
// - No token and no answer: a silent sign-in (prompt=none) starts; if the provider needs the person, one prompted
//   sign-in follows. A refused answer (forged, replayed, stale, an error) never starts another: no loop, and the app
//   opens signed out.
import { TOKEN_KEY } from '@s4/runtime/host';
import { exchangeCode, readCallback, startSignIn, withoutCallback, type SignInConfig } from '@s4/runtime/signin';

type Win = Pick<Window, 'location' | 'history' | 'sessionStorage' | 'crypto' | 'fetch'>;

/** An endpoint the app may call: https, or http to a loopback address (local runs), never with user info. */
export function endpointOk(v: unknown): v is string {
  if (typeof v !== 'string' || v.length > 500 || v.includes('@')) return false;
  try {
    const u = new URL(v);
    const host = u.hostname.replace(/\.$/, '');
    return u.protocol === 'https:' || (u.protocol === 'http:' && (host === 'localhost' || host === '127.0.0.1' || host === '[::1]'));
  } catch {
    return false;
  }
}

/** The server's sign-in settings, checked; anything else is "no sign-in". The redirect address is this app's own. */
export function parseConfig(j: unknown, origin: string): SignInConfig | null {
  if (!j || typeof j !== 'object') return null;
  const c = j as Record<string, unknown>;
  const str = (v: unknown, max: number) => typeof v === 'string' && v.length > 0 && v.length <= max;
  if (!endpointOk(c.authorization_endpoint) || !endpointOk(c.token_endpoint) || !endpointOk(c.redirect_uri)) return null;
  if (new URL(c.redirect_uri).origin !== origin) return null;
  if (!str(c.client_id, 200) || !str(c.scope, 500)) return null;
  return { authorization_endpoint: c.authorization_endpoint, token_endpoint: c.token_endpoint, redirect_uri: c.redirect_uri, client_id: c.client_id as string, scope: c.scope as string };
}

/** The usager app's path, next to this app's own: `native/` under the redirect address (the server serves it there). */
export function nativeBase(cfg: SignInConfig): string {
  return new URL('native/', cfg.redirect_uri).pathname;
}

/** A kept route the usager app opened: a path under its base on this origin, already in the form the URL parser gives
 *  (no dot segment, encoded or not, no backslash), goes back to it; anything else stays here. */
export function handsOff(cfg: SignInConfig, route: string): boolean {
  if (!/^\/(?![/\\])/.test(route)) return false;
  let u: URL;
  try {
    u = new URL(route, 'https://origin.invalid');
  } catch {
    return false;
  }
  return u.origin === 'https://origin.invalid' && `${u.pathname}${u.search}${u.hash}` === route && u.pathname.startsWith(nativeBase(cfg));
}

export type Boot = { kind: 'ready' } | { kind: 'leaving' } | { kind: 'refused'; reason: string };

function hasToken(w: Win, links: boolean): boolean {
  try {
    return !!w.sessionStorage.getItem(TOKEN_KEY) || (links && /^#token=/.test(w.location.hash));
  } catch {
    return false;
  }
}

/** Runs before the app starts. 'leaving': the tab is on its way to the provider; render nothing. */
export async function signInFirst(w: Win, cfg: SignInConfig | null, tokenLinks = false): Promise<Boot> {
  if (!cfg) return { kind: 'ready' };
  const store = w.sessionStorage;
  const cb = readCallback(w.location.search, store);
  if (cb.kind !== 'none') w.history.replaceState(null, '', withoutCallback(w.location.href));
  const go = async (silent: boolean, back: string) => {
    w.location.assign(await startSignIn(cfg, store, { silent, route: back }, w.crypto));
    return { kind: 'leaving' } as const;
  };
  switch (cb.kind) {
    case 'code': {
      const token = await exchangeCode(cfg, cb.code, cb.verifier, w.fetch.bind(w));
      if (!token) return { kind: 'refused', reason: 'exchange' };
      store.setItem(TOKEN_KEY, token);
      // the address the app was opened at: a path on this origin only (kept by this tab, checked all the same)
      if (!/^\/(?![/\\])/.test(cb.route)) return { kind: 'ready' };
      // a sign-in the usager app started (f-phone-app-signin): the same tab goes on to it, holding the token
      if (handsOff(cfg, cb.route)) {
        w.location.replace(cb.route);
        return { kind: 'leaving' };
      }
      w.history.replaceState(null, '', cb.route);
      return { kind: 'ready' };
    }
    case 'retry':
      return go(false, cb.route);
    case 'refused':
      return { kind: 'refused', reason: cb.reason };
    case 'none':
      if (hasToken(w, tokenLinks)) return { kind: 'ready' };
      return go(true, `${w.location.pathname}${w.location.search}${w.location.hash}`);
  }
}

/**
 * The server's settings: the browser sign-in, and whether a sign-in link's `#token=` is taken (GA22: such a link is
 * not tied to a sign-in this tab started, so only testkit builds of the server allow it, for the demo and the tests).
 * Absent, unreadable or wrong: no sign-in and no links.
 */
export type Settings = { signIn: SignInConfig | null; tokenLinks: boolean };

export function parseSettings(j: unknown, origin: string): Settings {
  const links = !!j && typeof j === 'object' && (j as Record<string, unknown>).token_links === true;
  return { signIn: parseConfig(j, origin), tokenLinks: links };
}

/** A sign-in link's token, kept only when the settings allow links (GA22); anything else keeps none. */
export function linkToKeep(s: Settings, link: string | null | undefined): string | null {
  return s.tokenLinks === true && typeof link === 'string' && link.length > 0 ? link : null;
}

/** The settings, from the page's own origin (`at`: the usager app's own address of them). */
export async function loadSettings(w: Win, at = 'signin.json'): Promise<Settings> {
  try {
    const r = await w.fetch(at, { cache: 'no-store', credentials: 'omit' });
    return r.ok ? parseSettings(await r.json(), w.location.origin) : { signIn: null, tokenLinks: false };
  } catch {
    return { signIn: null, tokenLinks: false };
  }
}
