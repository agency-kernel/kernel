// Browser sign-in (f-browser-signin, ADR 006): the authorization code flow with PKCE (RFC 7636, S256) for the served
// web app, a public client. Nothing here is a secret: the verifier and the state are made per sign-in, kept in this
// tab's sessionStorage, and used once.
//
// - start: a fresh verifier and state are kept for this tab, and the provider's authorize address is returned. The
//   app navigates to it at the top level (never a frame). `prompt: 'none'` first: a person still signed in at the
//   provider comes back without a prompt; `login_required` and its kin come back as `retry`, and the app starts again
//   without it.
// - callback: `?code&state` (or `?error&state`) is accepted only when the state equals the one this tab kept, and the
//   kept one is removed whatever happens (single use). A callback this tab did not start (another tab, a link someone
//   sent: login CSRF, GA22) is refused. A kept state older than PENDING_TTL_MS is refused too.
// - exchange: the code and the verifier are traded for the provider's access token, which the app keeps in this tab's
//   sessionStorage only (TOKEN_KEY, host.tsx), never in localStorage or the address.

export type SignInConfig = {
  authorization_endpoint: string;
  token_endpoint: string;
  client_id: string;
  scope: string;
  redirect_uri: string;
};

export type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;
export type Rand = Pick<Crypto, 'getRandomValues' | 'subtle'>;

export const PENDING_KEY = 's4.signin.pending';
export const PENDING_TTL_MS = 10 * 60 * 1000;
/** Answers to `prompt=none` that mean "the person has to act": start again with the provider's own prompt. */
const RETRY = new Set(['login_required', 'interaction_required', 'consent_required', 'account_selection_required']);

type Pending = { state: string; verifier: string; route: string; silent: boolean; at: number };

function b64url(bytes: Uint8Array): string {
  let s = '';
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

function random(rand: Rand): string {
  return b64url(rand.getRandomValues(new Uint8Array(32))); // 43 characters: RFC 7636's minimum entropy and length
}

/** The S256 challenge of a verifier (RFC 7636 4.2). */
export async function challengeOf(verifier: string, rand: Rand): Promise<string> {
  return b64url(new Uint8Array(await rand.subtle.digest('SHA-256', new TextEncoder().encode(verifier))));
}

/** Starts a sign-in for this tab and returns the provider's authorize address. `route`: the app route to open after. */
export async function startSignIn(cfg: SignInConfig, store: Store, opts: { silent: boolean; route?: string }, rand: Rand, now = Date.now()): Promise<string> {
  const pending: Pending = { state: random(rand), verifier: random(rand), route: opts.route ?? '', silent: opts.silent, at: now };
  store.setItem(PENDING_KEY, JSON.stringify(pending));
  const u = new URL(cfg.authorization_endpoint);
  const q = u.searchParams;
  q.set('response_type', 'code');
  q.set('client_id', cfg.client_id);
  q.set('redirect_uri', cfg.redirect_uri);
  q.set('scope', cfg.scope);
  q.set('state', pending.state);
  q.set('code_challenge', await challengeOf(pending.verifier, rand));
  q.set('code_challenge_method', 'S256');
  if (opts.silent) q.set('prompt', 'none');
  return u.toString();
}

export type Callback =
  | { kind: 'none' } // no sign-in answer in the address
  | { kind: 'code'; code: string; verifier: string; route: string }
  | { kind: 'retry'; route: string } // the silent attempt needs the person: start again with the prompt
  | { kind: 'refused'; reason: 'no_pending' | 'state_mismatch' | 'expired' | 'provider_error' | 'malformed' };

/** Equal-length strings compared without an early exit. */
function same(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let d = 0;
  for (let i = 0; i < a.length; i++) d |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return d === 0;
}

function readPending(v: string | null): Pending | null {
  if (!v) return null;
  try {
    const p = JSON.parse(v);
    return p && typeof p.state === 'string' && typeof p.verifier === 'string' && typeof p.at === 'number'
      ? { state: p.state, verifier: p.verifier, route: typeof p.route === 'string' ? p.route : '', silent: p.silent === true, at: p.at }
      : null;
  } catch {
    return null;
  }
}

/**
 * Reads the provider's answer from the address's query. Any answer (code, error or state present) uses up this tab's
 * kept sign-in, accepted or not; the caller removes the answer from the address either way.
 */
export function readCallback(search: string, store: Store, now = Date.now()): Callback {
  const q = new URLSearchParams(search);
  const code = q.get('code');
  const error = q.get('error');
  const state = q.get('state');
  if (code === null && error === null && state === null) return { kind: 'none' };
  const pending = readPending(store.getItem(PENDING_KEY));
  store.removeItem(PENDING_KEY);
  if (!pending) return { kind: 'refused', reason: 'no_pending' };
  if (state === null || !same(state, pending.state)) return { kind: 'refused', reason: 'state_mismatch' };
  if (now - pending.at > PENDING_TTL_MS || now < pending.at) return { kind: 'refused', reason: 'expired' };
  if (error !== null) return pending.silent && RETRY.has(error) ? { kind: 'retry', route: pending.route } : { kind: 'refused', reason: 'provider_error' };
  if (!code || code.length > 2048) return { kind: 'refused', reason: 'malformed' };
  return { kind: 'code', code, verifier: pending.verifier, route: pending.route };
}

/** The address without the provider's answer (code, state, error and its details), for history.replaceState. */
export function withoutCallback(href: string): string {
  const u = new URL(href);
  for (const k of ['code', 'state', 'error', 'error_description', 'error_uri', 'iss', 'session_state']) u.searchParams.delete(k);
  return `${u.pathname}${u.search}${u.hash}`;
}

/** Trades the code for the provider's access token. Any other answer is a refusal; the body is never shown. */
export async function exchangeCode(cfg: SignInConfig, code: string, verifier: string, fetchFn: typeof fetch): Promise<string | null> {
  const body = new URLSearchParams({ grant_type: 'authorization_code', code, redirect_uri: cfg.redirect_uri, client_id: cfg.client_id, code_verifier: verifier });
  try {
    const r = await fetchFn(cfg.token_endpoint, { method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded' }, body, credentials: 'omit', cache: 'no-store' });
    if (!r.ok) return null;
    const j = await r.json();
    const ok = j && typeof j.access_token === 'string' && j.access_token.length > 0 && typeof j.token_type === 'string' && j.token_type.toLowerCase() === 'bearer';
    return ok ? j.access_token : null;
  } catch {
    return null;
  }
}
