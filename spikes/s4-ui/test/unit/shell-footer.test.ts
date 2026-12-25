// Shell footer items and the light/dark switch (G29): `place: footer` on a navigation item, `scheme_switch` on the
// navigation; both optional, absent means as before. Footer items sit at the foot of a sidebar or rail and under
// "more" on bottom tabs; the switch is drawn by the web shell only and keeps the reader's choice on the device.
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { Navigation, type ScreenDoc } from '@s4/schema';
import { chosenScheme, flipScheme, isDark, keptScheme, schemeAtOpening, unsentKey } from '../../web/src/shell/scheme.ts';
import { bundleFor, core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const cat = parse(readFileSync(join(SPIKE, 'web/src/shell/footer.examples.yaml'), 'utf8'));
const clientOf = (id: string) => core.clients.find((c) => c.id === id)!;
const navOf = (size: string, client = 'web-1', patch?: (f: any) => void, roles = ['carer']) => {
  const { bundle, errors } = bundleFor('northwind-care', patch);
  assert.deepEqual(errors, []);
  return (compileScreen(bundle, { roles, size: size as any, client: clientOf(client), locale: 'en', route: 'page.me' }).doc as ScreenDoc).nav;
};
const nav = (more: object) => ({ format: 'ui/1', id: 'n', pattern: {}, items: [{ id: 'a', label: 'A', icon: 'help', href: 'https://x.example', kind: 'link', ...more }] });

test('props: both optional; place is main or footer; scheme_switch is a boolean', () => {
  assert.ok(Navigation.safeParse(nav({})).success);
  assert.ok(Navigation.safeParse(nav({ place: 'footer' })).success);
  assert.ok(!Navigation.safeParse(nav({ place: 'top' })).success);
  assert.ok(Navigation.safeParse({ ...nav({}), scheme_switch: true }).success);
  assert.ok(!Navigation.safeParse({ ...nav({}), scheme_switch: 'yes' }).success);
});

test('every footer catalogue case holds in the compiled navigation', () => {
  for (const c of cat.footer) {
    const patch = (f: any) => {
      f.navigation.pattern = { compact: c.pattern, medium: c.pattern, expanded: c.pattern, large: c.pattern };
      f.navigation.items = c.items.map((i: any) => ({ id: i.id, label: i.id, icon: 'help', kind: 'link', href: `https://help.northwind.example/${i.id}`, ...(i.place ? { place: i.place } : {}) }));
    };
    const n = navOf('large', 'web-1', patch);
    if (c.foot) assert.deepEqual(n.items.filter((i) => i.place === 'footer').map((i) => i.id), c.foot, c.id);
    if (c.tabs) {
      assert.deepEqual(n.items.map((i) => i.id), c.tabs, `${c.id}: tabs`);
      assert.deepEqual(n.more.map((i) => i.id), c.more, `${c.id}: more`);
    }
  }
});

test('every scheme catalogue case holds; a press flips light and dark', () => {
  for (const c of cat.scheme) assert.equal(chosenScheme(c.address ?? undefined, c.stored) ?? null, c.asks, c.id);
  assert.equal(flipScheme('light'), 'dark');
  assert.equal(flipScheme('dark'), 'light');
  assert.equal(flipScheme('high-contrast'), 'dark', 'any scheme but dark reads as off');
  assert.ok(isDark('dark') && !isDark('light') && !isDark(undefined));
});

test('the switch reaches the web shell only, and only when declared', () => {
  assert.equal(navOf('large').scheme_switch, true, 'declared: the web document carries it');
  assert.equal(navOf('large', 'native-1.4').scheme_switch, undefined, 'a native client draws no switch (its plain fallback)');
  assert.equal(navOf('large', 'web-1', (f) => delete f.navigation.scheme_switch).scheme_switch, undefined, 'absent: no switch');
});

test('a footer item still goes through the walk: one this role set may not use is gone', () => {
  const patch = (f: any) => f.navigation.items.push({ id: 'plan_foot', label: 'x', icon: 'calendar', route: 'page.planning', requires_query: 'q.occurrences.range', place: 'footer' });
  assert.ok(!navOf('large', 'web-1', patch).items.some((i) => i.id === 'plan_foot'), 'carer may not read q.occurrences.range');
  assert.ok(navOf('large', 'web-1', patch, ['coordinator']).items.some((i) => i.id === 'plan_foot' && i.place === 'footer'));
});

test("k-user-prefs: the person's kept scheme is light or dark only", () => {
  assert.equal(keptScheme({ scheme: 'dark' }), 'dark');
  assert.equal(keptScheme({ scheme: 'light', density: 'compact' }), 'light');
  for (const p of [{ scheme: 'high-contrast' }, {}, null, undefined] as (Record<string, string> | null | undefined)[]) assert.equal(keptScheme(p), undefined, JSON.stringify(p));
});

test("k-user-prefs: at an opening the person's own unsent choice wins and is sent again; else the kept one shows", () => {
  assert.deepEqual(schemeAtOpening('dark', 'light'), { show: 'dark', send: 'dark' });
  assert.deepEqual(schemeAtOpening(null, 'light'), { show: 'light' }, 'nothing unsent: the kept one');
  assert.deepEqual(schemeAtOpening('high-contrast', 'dark'), { show: 'dark' }, 'only light or dark is sent');
  assert.deepEqual(schemeAtOpening(null, undefined), {}, 'nothing kept: the device stays');
});

test('k-user-prefs: an unsent choice is kept per tenant and person, never per device', () => {
  assert.equal(unsentKey('t1', 'sub:ana'), 's4.scheme.unsent:t1/sub:ana');
  assert.notEqual(unsentKey('t1', 'sub:ana'), unsentKey('t1', 'sub:ben'));
  assert.notEqual(unsentKey('t1', 'sub:ana'), unsentKey('t2', 'sub:ana'));
});
