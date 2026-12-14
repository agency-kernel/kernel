// The shell header's mode switch (G29, walkthrough row 10): `mode_switch` on the navigation takes mode-switch@1's
// props; absent means as before. Each option is pruned like any route reference, the switch is sent only with two or
// more options left, and only to a client whose manifest lists mode-switch@1 (web-1 and native-1.4, not native-1.0).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { Navigation, type ScreenDoc } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const clientOf = (id: string) => core.clients.find((c) => c.id === id)!;
const SWITCH = {
  label: 'View',
  options: [
    { label: 'List', route: 'page.sessions', icon: 'calendar' },
    { label: 'Calendar', route: 'page.calendar' },
    { label: 'Learners', route: 'page.learners' },
  ],
};
const navOf = (roles: string[], client = 'web-1', sw: any = SWITCH) => {
  const { bundle, errors } = bundleFor('oakridge-tutoring', sw ? (f: any) => (f.navigation.mode_switch = structuredClone(sw)) : undefined);
  assert.deepEqual(errors, []);
  return (compileScreen(bundle, { roles, size: 'expanded', client: clientOf(client), locale: 'en', route: 'page.sessions' }).doc as ScreenDoc).nav;
};
const routes = (n: ScreenDoc['nav']) => n.mode_switch?.options.map((o) => o.route);

test('props: optional; mode-switch@1 props, closed, two to five options', () => {
  const base = { format: 'ui/1', id: 'n', pattern: {}, items: [{ id: 'a', label: 'A', icon: 'help', route: 'page.a' }] };
  assert.ok(Navigation.safeParse(base).success);
  assert.ok(Navigation.safeParse({ ...base, mode_switch: SWITCH }).success);
  assert.ok(!Navigation.safeParse({ ...base, mode_switch: { ...SWITCH, options: SWITCH.options.slice(0, 1) } }).success, 'one option is no switch');
  assert.ok(!Navigation.safeParse({ ...base, mode_switch: { ...SWITCH, when: 'true' } }).success, 'closed');
});

test('absent: no mode switch in the document, as before', () => {
  assert.equal(navOf(['coordinator'], 'web-1', null).mode_switch, undefined);
});

test('each option is pruned like a route: a principal keeps only the modes they may open', () => {
  const n = navOf(['coordinator']);
  assert.equal(n.mode_switch?.label, 'View');
  assert.deepEqual(routes(n), ['page.sessions', 'page.calendar', 'page.learners']);
  assert.equal(n.mode_switch?.options[0].icon, 'calendar');
  assert.deepEqual(routes(navOf(['tutor'])), ['page.sessions', 'page.calendar'], 'a tutor gets no option to the learners page');
});

test('fewer than two options left: no switch is sent', () => {
  const two = { ...SWITCH, options: [SWITCH.options[0], SWITCH.options[2]] };
  assert.deepEqual(routes(navOf(['coordinator'], 'web-1', two)), ['page.sessions', 'page.learners']);
  assert.equal(navOf(['tutor'], 'web-1', two).mode_switch, undefined, 'one option left is no switch');
});

test('sent to a client that draws mode-switch@1 only: web and native 1.4, not native 1.0', () => {
  assert.deepEqual(routes(navOf(['coordinator'], 'native-1.4')), routes(navOf(['coordinator'], 'web-1')));
  assert.equal(navOf(['coordinator'], 'native-1.0').mode_switch, undefined, 'native 1.0 cannot draw mode-switch@1');
});
