// G105: "Sign out" in the shell. The runtime's signOut forgets the tab's sign-in before it leaves; the navigation's
// `sign_out` reaches every client's document, and its end-session URL is a link like any other (https, link_hosts).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { ScreenDoc } from '@s4/schema';
import { compileScreen } from '@s4/compiler';
import { signOut, TOKEN_KEY } from '@s4/runtime/host';
import { bundleFor, core } from './helpers.ts';

function tab(store: Record<string, string>, refuse = false) {
  const went: string[] = [];
  return {
    went,
    store,
    w: {
      sessionStorage: { removeItem: (k: string) => { if (refuse) throw new Error('refused'); delete store[k]; } },
      location: { pathname: '/app/', assign: (u: string) => went.push(u) },
    },
  };
}

test('G105: signing out forgets the token and the named keys, then opens the end-session page', () => {
  const t = tab({ [TOKEN_KEY]: 'secret', 's4.native.selection': '{}', other: 'kept' });
  signOut(t.w, 'https://idp.example.test/oidc/v1/end_session', ['s4.native.selection']);
  assert.deepEqual(t.store, { other: 'kept' }, 'G105 TOKEN FORGOTTEN');
  assert.deepEqual(t.went, ['https://idp.example.test/oidc/v1/end_session'], 'G105 END SESSION OPENED');
});

test('G105: without an end-session URL the start page opens; refused storage still leaves', () => {
  const t = tab({ [TOKEN_KEY]: 'secret' });
  signOut(t.w);
  assert.deepEqual(t.went, ['/app/'], 'the page itself, without its route');
  const s = tab({ [TOKEN_KEY]: 'secret' });
  signOut(s.w, undefined, [], '/app/native/');
  assert.deepEqual(s.went, ['/app/native/'], 'the start page the app names');
  const r = tab({ [TOKEN_KEY]: 'secret' }, true);
  signOut(r.w);
  assert.deepEqual(r.went, ['/app/'], 'a private window still leaves the page');
});

const withSignOut = (end?: string, hosts: string[] = ['idp.example.test']) =>
  bundleFor('northwind-care', (f: any) => {
    f.tenant.link_hosts = [...f.tenant.link_hosts, ...hosts];
    f.navigation.sign_out = end ? { end_session: end } : {};
  });

test('G105: the navigation sign_out reaches the document of every client; its URL is checked like a link', () => {
  const ok = withSignOut('https://idp.example.test/end');
  assert.deepEqual(ok.errors.filter((e) => /link|schema/.test(e.code)), []);
  for (const client of core.clients) {
    const d = compileScreen(ok.bundle, { roles: [ok.bundle.files.tenant.roles[0]], size: 'large', client, locale: ok.bundle.files.tenant.locales[0], route: Object.keys(ok.bundle.pages)[0] }).doc as ScreenDoc;
    if (d.kind !== 'screen') continue;
    assert.deepEqual(d.nav.sign_out, { end_session: 'https://idp.example.test/end' }, `G105 SIGN OUT IN THE ${client.id} DOCUMENT`);
  }
  const plain = withSignOut();
  const d = compileScreen(plain.bundle, { roles: [plain.bundle.files.tenant.roles[0]], size: 'large', client: core.clients[0], locale: plain.bundle.files.tenant.locales[0], route: Object.keys(plain.bundle.pages)[0] }).doc as ScreenDoc;
  assert.deepEqual(d.nav.sign_out, {}, 'declared without a URL: drawn, and leaves for the start page');
  for (const bad of ['https://elsewhere.example.test/end', 'http://idp.example.test/end', 'javascript:alert(1)']) {
    const codes = withSignOut(bad).errors.filter((e) => e.code === 'ui.link.not_allowed');
    assert.ok(codes.some((e) => e.params.where === 'nav.sign_out'), `G105 END SESSION HOST CHECKED: ${bad}`);
  }
});
