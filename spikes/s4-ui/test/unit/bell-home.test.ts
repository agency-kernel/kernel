// G-PCM2-BELL: the bell's route may be `page.home`, the address every renderer opens, which each principal resolves to
// its own landing page (`screens.home` or its variants). A bell pointing at one fixed page is dropped for a role that
// may not open that page; pointed home it stays for every role that may read the inbox.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring'; // a plain `screens.home`, no route variants declared
const web = core.clients.find((c) => c.id === 'web-1')!;
const withBell = (route: string) => bundleFor(TENANT, (f: any) => (f.navigation.bell = { query: 'q.inbox', route }));
const bellOf = (b: any, role: string) => (compileScreen(b.bundle, { roles: [role], size: 'expanded', client: web, locale: 'en', route: 'page.home' } as any).doc as any).nav.bell;

test('G-PCM2-BELL a bell routed home validates and stays for each role, where a fixed page drops it', () => {
  const home = withBell('page.home');
  assert.deepEqual(home.errors, [], 'PCM2-BELL: PAGE.HOME IS A ROUTE');
  for (const role of ['manager', 'coordinator', 'tutor']) assert.deepEqual(bellOf(home, role), { query: 'q.inbox', route: 'page.home' }, `PCM2-BELL: ${role.toUpperCase()} KEEPS THE BELL`);
  // the same bell on a page a tutor may not open: gone for the tutor
  const fixed = withBell('page.learners');
  assert.deepEqual(fixed.errors, []);
  assert.equal(bellOf(fixed, 'tutor'), undefined, 'a fixed page the role may not open drops the bell');
});

test('G-PCM2-BELL the home itself is still declared: `screens.home: page.home` alone is refused', () => {
  const codes = bundleFor(TENANT, (f: any) => (f.screens.home = 'page.home')).errors.map((e: any) => `${e.code}:${e.params.node}`);
  assert.ok(codes.includes('ui.ref.unknown_route:screens.home'), 'PCM2-BELL: A HOME POINTING AT ITSELF IS REFUSED');
  assert.ok(withBell('page.nowhere').errors.some((e: any) => e.code === 'ui.ref.unknown_route'), 'an unknown route is still refused');
});
