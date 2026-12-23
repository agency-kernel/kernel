// The usager app's session in a browser (native/src/shell/session.web.ts, f-phone-app-signin), on a fake window: a
// sign-in link's token is kept only when the server's settings allow links (GA22, rev1 #74). Each case imports a
// fresh copy of the module, which holds the page's session.
import test from 'node:test';
import assert from 'node:assert/strict';
import { webcrypto } from 'node:crypto';

const ORIGIN = 'https://app.example.test';

function fakeWindow(href: string, settings: unknown) {
  const u = new URL(href);
  const items = new Map<string, string>();
  const loc = { href: u.href, origin: u.origin, pathname: u.pathname, search: u.search, hash: u.hash, assigned: [] as string[], assign(to: string) { this.assigned.push(to); }, replace(to: string) { this.assigned.push(to); } };
  const set = (to: string) => { const n = new URL(to, loc.href); Object.assign(loc, { href: n.href, pathname: n.pathname, search: n.search, hash: n.hash }); };
  return {
    loc,
    items,
    location: loc,
    history: { state: null, replaceState: (_s: unknown, _t: string, to: string) => set(to) },
    sessionStorage: { getItem: (k: string) => items.get(k) ?? null, setItem: (k: string, v: string) => void items.set(k, v), removeItem: (k: string) => void items.delete(k) },
    crypto: webcrypto,
    fetch: async () => new Response(JSON.stringify(settings), { status: 200 }),
    addEventListener() {},
  };
}

async function launch(settings: unknown, n: number) {
  const w = fakeWindow(`${ORIGIN}/app/native/?tenant=acme&roles=learner#token=link-tok`, settings);
  (globalThis as any).window = w;
  const mod = await import(`../../native/src/shell/session.web.ts?case=${n}`);
  const session = await mod.sessionReady();
  return { w, session };
}

test('a product build (links off): the usager app keeps no sign-in link token, and the address loses it', async () => {
  const { w, session } = await launch({}, 1);
  assert.equal(w.items.get('s4.token'), undefined, 'the usager app keeps no link token when the settings allow no links');
  assert.equal(session.sel.token, undefined);
  assert.equal(w.loc.hash, '');
  assert.ok(!w.loc.href.includes('link-tok'));
});

test('a testkit build (links on): the link signs the usager app in', async () => {
  const { w, session } = await launch({ token_links: true }, 2);
  assert.equal(w.items.get('s4.token'), 'link-tok');
  assert.equal(session.sel.token, 'link-tok');
});
