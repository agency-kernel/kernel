// k-list-refresh: a block's header action that reads named blocks of the page again. An id the page does not declare,
// or a block reading no query, is refused when the config loads; a target this principal does not get is left out of
// the action, and the action with it when none is left.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileScreen } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const web = core.clients.find((c) => c.id === 'web-1')!;
// a card over the sessions (a manager may not read them) beside the page's learners list (`list`)
const SESSIONS = { type: 'block', id: 'upcoming', block: 'widget-card@1', props: { title: 'Upcoming sessions', list: { query: 'q.sessions.list', title: 'title' } } };
const head = (refresh: string[]) => ({
  type: 'block',
  id: 'head',
  block: 'widget-card@1',
  props: { variant: 'section', title: 'Learners' },
  actions: [{ refresh, label: 'Read the lists again', icon: 'refresh' }],
});
const build = (refresh: string[]) =>
  bundleFor(TENANT, (f: any) => {
    f.pages['page.learners'].layout.children.unshift(head(refresh), structuredClone(SESSIONS));
  });
const codes = (refresh: string[]) => build(refresh).errors.map((e) => `${e.code}:${e.params.node}:${e.params.target}`);
const headOf = (refresh: string[], roles: string[]) => {
  const doc = compileScreen(build(refresh).bundle, { roles, size: 'expanded', client: web, locale: 'en', route: 'page.learners' }).doc as any;
  return doc.root.children.find((n: any) => n.id === 'head');
};

test('k-list-refresh: A REFRESH ACTION NAMES BLOCKS OF ITS PAGE THAT READ A QUERY', () => {
  assert.deepEqual(codes(['list', 'upcoming']), [], 'a list and a card over a query validate');
  assert.deepEqual(codes(['list', 'no_such_list']), ['ui.refresh.unknown_target:page.learners.head:no_such_list'], 'AN UNKNOWN NODE ID IS REFUSED');
  // the saved views read no query: reading them again reads nothing
  assert.deepEqual(codes(['views']), ['ui.refresh.unknown_target:page.learners.head:views'], 'A BLOCK READING NO QUERY IS REFUSED');
});

test('k-list-refresh: THE ACTION IS SENT WITH THE TARGETS THIS PRINCIPAL GETS, AND DROPPED WITH NONE', () => {
  const both = headOf(['list', 'upcoming'], ['coordinator']);
  assert.deepEqual(both.actions, [{ kind: 'refresh', nodes: ['list', 'upcoming'], label: 'Read the lists again', icon: 'refresh' }]);
  // a manager may not read the sessions: the card is not sent, nor is it named
  assert.deepEqual(headOf(['list', 'upcoming'], ['manager']).actions[0]?.nodes, ['list'], 'A TARGET THE PRINCIPAL DOES NOT GET IS LEFT OUT');
  assert.deepEqual(headOf(['upcoming'], ['manager']).actions, [], 'AN ACTION LEFT WITH NO TARGET IS DROPPED');
});

// rev pre-review F1, F2: a block's data read keyed on the page tick alone never reads again when a refresh names its
// block. Every `ctx.tick` in the renderers is a meta read (its fields and labels, not the block's rows) or the shell's.
test('k-list-refresh: EVERY DATA READ OF A BLOCK KEYS ON readTick, NOT ON THE PAGE TICK ALONE', () => {
  const root = new URL('../../', import.meta.url).pathname;
  const files = (dir: string): string[] =>
    readdirSync(join(root, dir), { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? files(join(dir, e.name)) : /\.tsx?$/.test(e.name) && !/\.test\./.test(e.name) ? [join(dir, e.name)] : []));
  // the shell's badges (main.tsx, NativeApp.tsx), and meta reads keyed on their entity
  const META = /^\s*\}, \[(ent|entity), ctx\.tick\]\);$/;
  const SHELL = /(^|\/)(main|NativeApp)\.tsx$/;
  const found = ['web/src', 'native/src']
    .flatMap(files)
    .filter((f) => !SHELL.test(f))
    .flatMap((f) => readFileSync(join(root, f), 'utf8').split('\n').map((l, i) => [f, i + 1, l] as const))
    .filter(([, , l]) => /ctx\.tick\b/.test(l) && !/^\s*(\/\/|\*)/.test(l) && !META.test(l))
    .map(([f, n, l]) => `${f}:${n}: ${l.trim()}`);
  assert.deepEqual(found, [], 'A DATA READ KEYED ON THE PAGE TICK ALONE');
});
