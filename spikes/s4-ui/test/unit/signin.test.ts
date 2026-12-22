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
