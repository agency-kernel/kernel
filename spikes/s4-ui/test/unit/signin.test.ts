// Browser sign-in (f-browser-signin): the code flow with PKCE kept per tab (runtime/src/signin.ts). Each refusal
// below is a wall-checklist identity probe: a callback this tab did not start, a replayed one, a stale one, and the
// silent attempt that needs the person.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash, webcrypto } from 'node:crypto';
import { PENDING_KEY, PENDING_TTL_MS, exchangeCode, readCallback, startSignIn, withoutCallback, type SignInConfig } from '../../runtime/src/signin.ts';

const cfg: SignInConfig = {
  authorization_endpoint: 'https://id.example.test/oauth/v2/authorize',
  token_endpoint: 'https://id.example.test/oauth/v2/token',
  client_id: 'web-app',
  scope: 'openid urn:example:aud:tenant',
  redirect_uri: 'https://app.example.test/app/',
};
const rand = webcrypto as unknown as Parameters<typeof startSignIn>[3];

function memStore() {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), removeItem: (k: string) => void m.delete(k), m };
}

async function started(opts = { silent: false, route: '' }, now = 1_000_000) {
  const store = memStore();
  const url = new URL(await startSignIn(cfg, store, opts, rand, now));
  return { store, url, state: url.searchParams.get('state')! };
}

test('the authorize address: code flow, S256 challenge of the kept verifier, fresh state, prompt=none only when silent', async () => {
  const { store, url, state } = await started({ silent: true, route: '/clients' });
  const q = url.searchParams;
  assert.equal(`${url.origin}${url.pathname}`, cfg.authorization_endpoint);
  assert.equal(q.get('response_type'), 'code');
  assert.equal(q.get('client_id'), 'web-app');
  assert.equal(q.get('redirect_uri'), cfg.redirect_uri);
  assert.equal(q.get('scope'), cfg.scope);
  assert.equal(q.get('code_challenge_method'), 'S256');
  assert.equal(q.get('prompt'), 'none');
  const kept = JSON.parse(store.m.get(PENDING_KEY)!);
  assert.equal(kept.state, state);
  assert.match(kept.verifier, /^[A-Za-z0-9_-]{43}$/);
  assert.equal(q.get('code_challenge'), createHash('sha256').update(kept.verifier).digest('base64url'));
  assert.ok(!url.toString().includes(kept.verifier), 'the verifier never leaves the tab');
  const second = await started();
  assert.notEqual(second.state, state, 'each sign-in has its own state');
  assert.equal(second.url.searchParams.get('prompt'), null);
});

test('the callback of this tab gives the code and the verifier, once', async () => {
  const { store, state } = await started({ silent: false, route: '/clients' });
  const verifier = JSON.parse(store.m.get(PENDING_KEY)!).verifier;
  const cb = readCallback(`?code=abc&state=${state}`, store, 1_000_100);
  assert.deepEqual(cb, { kind: 'code', code: 'abc', verifier, route: '/clients' });
  assert.equal(store.m.has(PENDING_KEY), false);
  assert.deepEqual(readCallback(`?code=abc&state=${state}`, store, 1_000_200), { kind: 'refused', reason: 'no_pending' }, 'a replayed callback is refused');
});

test('login CSRF (GA22): a callback this tab did not start is refused, and uses up what this tab kept', async () => {
  const { store } = await started();
  assert.deepEqual(readCallback('?code=attacker&state=forged', store), { kind: 'refused', reason: 'state_mismatch' });
  assert.equal(store.m.has(PENDING_KEY), false, 'a forged answer leaves nothing to retry with');
  assert.deepEqual(readCallback('?code=attacker&state=forged', memStore()), { kind: 'refused', reason: 'no_pending' }, 'a fresh tab with a sent link');
  const other = await started();
  assert.deepEqual(readCallback('?code=attacker', other.store), { kind: 'refused', reason: 'state_mismatch' }, 'no state at all');
});

test('a kept sign-in older than its lifetime is refused', async () => {
  const { store, state } = await started({ silent: false, route: '' }, 1_000_000);
  assert.deepEqual(readCallback(`?code=abc&state=${state}`, store, 1_000_000 + PENDING_TTL_MS + 1), { kind: 'refused', reason: 'expired' });
});

test('the silent attempt that needs the person comes back as retry; other provider errors are refused', async () => {
  const silent = await started({ silent: true, route: '/x' });
  assert.deepEqual(readCallback(`?error=login_required&state=${silent.state}`, silent.store, 1_000_100), { kind: 'retry', route: '/x' });
  const prompted = await started({ silent: false, route: '/x' });
  assert.deepEqual(readCallback(`?error=login_required&state=${prompted.state}`, prompted.store, 1_000_100), { kind: 'refused', reason: 'provider_error' }, 'no loop after the prompt');
  const denied = await started({ silent: true, route: '' });
  assert.deepEqual(readCallback(`?error=access_denied&state=${denied.state}`, denied.store, 1_000_100), { kind: 'refused', reason: 'provider_error' });
});

test('an address with no answer is left alone; the answer leaves the address and the rest stays', () => {
  const store = memStore();
  store.setItem(PENDING_KEY, '{"state":"s","verifier":"v","at":1}');
  assert.deepEqual(readCallback('?tenant=acme&roles=coordinator', store), { kind: 'none' });
  assert.equal(store.m.has(PENDING_KEY), true);
  assert.equal(withoutCallback('https://app.example.test/app/?tenant=acme&code=abc&state=s&iss=x#/clients'), '/app/?tenant=acme#/clients');
  assert.equal(withoutCallback('https://app.example.test/app/?error=login_required&error_description=x&state=s'), '/app/');
});

test('the code exchange: form body with the verifier, no cookies; only a bearer access token is taken', async () => {
  const calls: { url: string; init: RequestInit }[] = [];
  const answer = (status: number, body: unknown) => (async (url: string, init: RequestInit) => {
    calls.push({ url, init });
    return new Response(JSON.stringify(body), { status });
  }) as unknown as typeof fetch;
  assert.equal(await exchangeCode(cfg, 'abc', 'ver', answer(200, { access_token: 'tok', token_type: 'Bearer', id_token: 'x' })), 'tok');
  const { url, init } = calls[0];
  assert.equal(url, cfg.token_endpoint);
  assert.equal(init.credentials, 'omit');
  const body = new URLSearchParams(String(init.body));
  assert.deepEqual(Object.fromEntries(body), { grant_type: 'authorization_code', code: 'abc', redirect_uri: cfg.redirect_uri, client_id: 'web-app', code_verifier: 'ver' });
  assert.equal(await exchangeCode(cfg, 'abc', 'ver', answer(400, { error: 'invalid_grant' })), null);
  assert.equal(await exchangeCode(cfg, 'abc', 'ver', answer(200, { access_token: 'tok', token_type: 'mac' })), null);
  assert.equal(await exchangeCode(cfg, 'abc', 'ver', answer(200, { token_type: 'Bearer' })), null);
  assert.equal(await exchangeCode(cfg, 'abc', 'ver', (async () => { throw new Error('offline'); }) as unknown as typeof fetch), null);
});

// The launch wiring (web/src/signin.ts): settings, the silent attempt, one prompted retry, no loop after a refusal.
import { endpointOk, parseConfig, signInFirst } from '../../web/src/signin.ts';

const APP = 'https://app.example.test';
const settings = { ...cfg };

function fakeWin(href: string, store = memStore(), answer: unknown = { access_token: 'tok', token_type: 'Bearer' }) {
  const u = new URL(href);
  const loc = { href: u.href, origin: u.origin, pathname: u.pathname, search: u.search, hash: u.hash, assigned: [] as string[], assign(to: string) { this.assigned.push(to); }, replaced: [] as string[], replace(to: string) { this.replaced.push(to); } };
  const set = (to: string) => { const n = new URL(to, loc.href); Object.assign(loc, { href: n.href, pathname: n.pathname, search: n.search, hash: n.hash }); };
  const fetched: string[] = [];
  const w = {
    location: loc,
    history: { replaceState: (_s: unknown, _t: string, to: string) => set(to) },
    sessionStorage: store,
    crypto: webcrypto,
    fetch: async (url: string) => { fetched.push(url); return new Response(JSON.stringify(answer), { status: 200 }); },
  };
  return { w: w as any, loc, store, fetched };
}

test('settings: https endpoints (or loopback http), the redirect on the app origin, no user info; else no sign-in', () => {
  assert.ok(parseConfig(settings, APP));
  assert.equal(parseConfig({ ...settings, redirect_uri: 'https://evil.example.test/app/' }, APP), null);
  assert.equal(parseConfig({ ...settings, token_endpoint: 'http://id.example.test/token' }, APP), null);
  assert.equal(parseConfig({ ...settings, authorization_endpoint: 'https://good.example.test@evil.example.test/' }, APP), null);
  assert.equal(parseConfig({ ...settings, client_id: '' }, APP), null);
  assert.equal(parseConfig('<html>', APP), null);
  assert.ok(endpointOk('http://localhost:8080/authorize') && endpointOk('http://localhost.:8080/x'));
  assert.ok(!endpointOk('http://192.168.1.4/authorize') && !endpointOk('javascript:alert(1)'));
});

test('no settings: nothing changes; a token in the tab: no sign-in', async () => {
  const none = fakeWin(`${APP}/app/?tenant=acme`);
  assert.deepEqual(await signInFirst(none.w, null), { kind: 'ready' });
  assert.equal(none.loc.assigned.length, 0);
  const signed = fakeWin(`${APP}/app/`);
  signed.store.setItem('s4.token', 't');
  assert.deepEqual(await signInFirst(signed.w, settings), { kind: 'ready' });
  assert.equal(signed.loc.assigned.length, 0);
});

test('launch with no token: silent sign-in, then the code is traded and the opened address comes back', async () => {
  const a = fakeWin(`${APP}/app/?tenant=acme&roles=coordinator#/clients`);
  assert.deepEqual(await signInFirst(a.w, settings), { kind: 'leaving' });
  const to = new URL(a.loc.assigned[0]);
  assert.equal(to.searchParams.get('prompt'), 'none');
  const back = fakeWin(`${APP}/app/?code=abc&state=${to.searchParams.get('state')}`, a.store);
  assert.deepEqual(await signInFirst(back.w, settings), { kind: 'ready' });
  assert.equal(back.store.getItem('s4.token'), 'tok');
  assert.deepEqual(back.fetched, [cfg.token_endpoint]);
  assert.equal(`${back.loc.pathname}${back.loc.search}${back.loc.hash}`, '/app/?tenant=acme&roles=coordinator#/clients');
  assert.equal(back.loc.assigned.length, 0);
});

test('the provider needs the person: one prompted sign-in; a refusal starts nothing and leaves no code in the address', async () => {
  const a = fakeWin(`${APP}/app/`);
  await signInFirst(a.w, settings);
  const state = new URL(a.loc.assigned[0]).searchParams.get('state');
  const b = fakeWin(`${APP}/app/?error=login_required&state=${state}`, a.store);
  assert.deepEqual(await signInFirst(b.w, settings), { kind: 'leaving' });
  assert.equal(new URL(b.loc.assigned[0]).searchParams.get('prompt'), null);
  const forged = fakeWin(`${APP}/app/?tenant=acme&code=attacker&state=forged`, b.store);
  assert.deepEqual(await signInFirst(forged.w, settings), { kind: 'refused', reason: 'state_mismatch' });
  assert.equal(forged.loc.assigned.length, 0, 'no loop after a refusal');
  assert.equal(forged.loc.search, '?tenant=acme');
  assert.equal(forged.store.getItem('s4.token'), null);
  assert.equal(forged.fetched.length, 0, 'a forged code is never sent to the provider');
});

test('a token the provider refuses to issue: signed out, nothing kept', async () => {
  const a = fakeWin(`${APP}/app/`);
  await signInFirst(a.w, settings);
  const state = new URL(a.loc.assigned[0]).searchParams.get('state');
  const b = fakeWin(`${APP}/app/?code=abc&state=${state}`, a.store, { error: 'invalid_grant' });
  assert.deepEqual(await signInFirst(b.w, settings), { kind: 'refused', reason: 'exchange' });
  assert.equal(b.store.getItem('s4.token'), null);
});

// GA22: a sign-in link's `#token=` is taken only when the server allows links (its testkit builds: the demo, the tests).
import { parseSettings } from '../../web/src/signin.ts';
import { takeToken } from '../../runtime/src/host.tsx';

test('links off: the fragment leaves the address, the link token is never taken, the tab keeps its own', () => {
  const { w, loc, store } = fakeWin(`${APP}/app/?tenant=acme#token=attacker&to=%2Fclients`);
  store.setItem('s4.token', 'mine');
  assert.equal(takeToken(w, { links: false }), 'mine', 'a link token is not taken from a link when links are off');
  assert.equal(store.getItem('s4.token'), 'mine', 'the tab keeps its own token');
  assert.equal(`${loc.pathname}${loc.search}${loc.hash}`, '/app/?tenant=acme#/clients');
  const fresh = fakeWin(`${APP}/app/#token=attacker`);
  assert.equal(takeToken(fresh.w, { links: false }), undefined, 'a fresh tab takes nothing from a link');
  assert.equal(fresh.store.getItem('s4.token'), null);
  assert.equal(takeToken(fakeWin(`${APP}/app/#token=demo`).w, { links: true }), 'demo', 'links on: as before');
});

test('settings: links only when the server says exactly true; absent or anything else is off', () => {
  assert.equal(parseSettings({ token_links: true }, APP).tokenLinks, true);
  for (const j of [{}, { token_links: 'true' }, { token_links: 1 }, null, '<html>']) assert.equal(parseSettings(j, APP).tokenLinks, false, JSON.stringify(j));
  assert.equal(parseSettings({ token_links: true }, APP).signIn, null, 'links alone are no sign-in');
  assert.ok(parseSettings({ ...settings, token_links: false }, APP).signIn);
});

test('links off and a link in the address: the tab signs in at the provider instead', async () => {
  const off = fakeWin(`${APP}/app/#token=attacker`);
  assert.deepEqual(await signInFirst(off.w, settings, false), { kind: 'leaving' });
  const on = fakeWin(`${APP}/app/#token=demo`);
  assert.deepEqual(await signInFirst(on.w, settings, true), { kind: 'ready' });
});

test('the address that comes back is a path on this origin only, never another host', async () => {
  for (const route of ['//evil.example.test/x', '/\\evil.example.test/x']) {
    const a = fakeWin(`${APP}/app/`);
    await signInFirst(a.w, settings);
    const state = new URL(a.loc.assigned[0]).searchParams.get('state');
    const kept = JSON.parse(a.store.getItem(PENDING_KEY)!);
    a.store.setItem(PENDING_KEY, JSON.stringify({ ...kept, route }));
    const back = fakeWin(`${APP}/app/?code=abc&state=${state}`, a.store);
    assert.deepEqual(await signInFirst(back.w, settings), { kind: 'ready' });
    assert.equal(back.loc.href, `${APP}/app/`, `a kept route to another host is not restored: ${route}`);
  }
});

import { handsOff, linkToKeep } from '../../web/src/signin.ts';
import { TOKEN_KEY } from '../../runtime/src/host.tsx';

test('a sign-in the usager app started comes back to the web app, which goes on to it holding the token', async () => {
  const route = '/app/native/page.sessions?week=2';
  const a = fakeWin(`${APP}/app/native/page.sessions?week=2`);
  await signInFirst(a.w, settings);
  const state = new URL(a.loc.assigned[0]).searchParams.get('state');
  assert.equal(JSON.parse(a.store.getItem(PENDING_KEY)!).route, route);
  const back = fakeWin(`${APP}/app/?code=abc&state=${state}`, a.store);
  assert.deepEqual(await signInFirst(back.w, settings), { kind: 'leaving' });
  assert.deepEqual(back.loc.replaced, [route], 'the same tab goes on to the usager app, in place of the callback');
  assert.equal(back.store.getItem(TOKEN_KEY), 'tok');
  assert.equal(back.loc.search, '', 'the answer left the address first');
});

test('only the usager app\'s own paths are handed on: nothing else leaves the web app', () => {
  assert.ok(handsOff(settings, '/app/native/') && handsOff(settings, '/app/native/page.x?a=1#b'));
  for (const route of ['/app/', '/app/#/page.x', '/app/nativex/', '/app/native', '/app/native/../x', '/app/native/%2e%2e/x', '/app/native/%2E./x', '//evil.example.test/app/native/', '/\\evil.example.test/app/native/', '/app/native/\\..\\x']) {
    assert.equal(handsOff(settings, route), false, `only the usager app's own path is handed on: ${route}`);
  }
});

test('the usager app keeps a sign-in link\'s token only when the settings allow links', () => {
  const on = parseSettings({ token_links: true }, APP);
  const off = parseSettings({}, APP);
  assert.equal(linkToKeep(off, 'tok'), null, 'the usager app keeps no link token when links are off');
  assert.equal(linkToKeep(parseSettings({ token_links: 'true' }, APP), 'tok'), null);
  assert.equal(linkToKeep(on, 'tok'), 'tok');
  assert.equal(linkToKeep(on, ''), null);
  assert.equal(linkToKeep(on, null), null);
});
