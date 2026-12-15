// Host checks and a trailing dot (wall checklist, "Known misses": host checks): `example.test.` is the same DNS name
// as `example.test`, so the build's link check (`hostKey`) gives it the same verdict and the deny-list (`localOrIp`)
// still refuses it; no check is bypassed by a dot. The media block refuses a trailing dot outright, as kernel D11 does
// (media.test.ts "refusal 4b"). Also: a block's declared hosts against the tenant's `link_hosts` (ku-2).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { BLOCK_PROPS, hostKey, localOrIp, roleFields } from '@s4/schema';
import { bundleFor } from './helpers.ts';

test('hostKey: one trailing dot is dropped, and only one', () => {
  assert.equal(hostKey('example.test.'), 'example.test');
  assert.equal(hostKey('example.test'), 'example.test');
  assert.equal(hostKey('example.test..'), 'example.test.');
});

test('localOrIp a, one trailing dot: still local', () => {
  for (const h of ['localhost', 'localhost.', 'app.localhost.', '127.0.0.1', '[::1]']) assert.equal(localOrIp(h), true, h);
  for (const h of ['example.test', 'example.test.', 'localhost.example.test.', 'notlocalhost.']) assert.equal(localOrIp(h), false, h);
});

test('localOrIp b, several trailing dots: still local', () => {
  for (const h of ['localhost..', 'app.localhost...', '127.0.0.1..']) assert.equal(localOrIp(h), true, h);
});

// northwind-care declares link_hosts [help.northwind.example] and a nav link to it.
const linkErrors = (href: string, linkHosts?: string[]) =>
  bundleFor('northwind-care', (f: any) => {
    f.navigation.items.find((i: any) => i.id === 'help').href = href;
    if (linkHosts) f.tenant.link_hosts = linkHosts;
  }).errors.filter((e) => e.code === 'ui.link.not_allowed');

test('link check a, link host: a trailing dot gets the same verdict as the host without it', () => {
  for (const [href, ok] of [
    ['https://help.northwind.example/carers', true],
    ['https://evil.example/carers', false],
    ['https://sub.help.northwind.example/carers', false],
    ['http://help.northwind.example/carers', false],
  ] as const) {
    const dotted = href.replace(/^(\w+:\/\/[^/]+)/, '$1.');
    assert.equal(linkErrors(href).length === 0, ok, href);
    assert.equal(linkErrors(dotted).length === 0, ok, dotted);
  }
  // only one dot: an empty label is no declared host
  assert.equal(linkErrors('https://help.northwind.example../carers').length, 1);
});

test('link check b, link_hosts entry: an entry written with a trailing dot is the same host, and that host only', () => {
  assert.equal(linkErrors('https://help.northwind.example/carers', ['help.northwind.example.']).length, 0);
  assert.equal(linkErrors('https://help.northwind.example./carers', ['help.northwind.example.']).length, 0);
  assert.equal(linkErrors('https://evil.example./carers', ['help.northwind.example.']).length, 1);
});

// ku-2: a block's declared hosts (role `host`, media@1 `hosts`) must be in the tenant's link_hosts.
const mediaErrors = (hosts: string[], linkHosts: string[]) =>
  bundleFor('oakridge-tutoring', (f: any) => {
    f.tenant.link_hosts = linkHosts;
    f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'media', block: 'media@1', props: { query: 'q.learners.list', fields: { url: 'email', title: 'last_name' }, hosts } });
  }).errors.filter((e) => e.code === 'ui.link.not_allowed');

test('block hosts: a declared host outside link_hosts is refused at build (ku-2)', () => {
  assert.deepEqual(roleFields(BLOCK_PROPS['media@1']).filter((r) => r.meta.is === 'host').map((r) => r.path), ['hosts[]']);
  assert.deepEqual(mediaErrors(['media.example.org'], ['media.example.org']), []);
  assert.deepEqual(mediaErrors(['media.example.org'], ['media.example.org.']), [], 'a link_hosts entry with a trailing dot');
  assert.deepEqual(mediaErrors([], []), []);
  assert.deepEqual(mediaErrors(['evil.example.com'], []).map((e) => e.params.href), ['evil.example.com']);
  assert.deepEqual(mediaErrors(['media.example.org', 'evil.example.com'], ['media.example.org']).map((e) => e.params.href), ['evil.example.com']);
  assert.deepEqual(mediaErrors(['sub.media.example.org'], ['media.example.org']).length, 1);
});
