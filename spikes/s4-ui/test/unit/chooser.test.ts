// chooser@1 (block B6): each option carries its own ref, so the generic access walk drops a denied option whole and
// a chooser with nothing left is not sent; the renderer logic shows only well-formed options and maps each to the
// action it runs.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, CHOOSER_MAX_OPTIONS, type ScreenDoc } from '@s4/schema';
import { actionOf, shownOptions } from '../../web/src/blocks/chooser/logic.ts';
import { bundleFor, core } from './helpers.ts';

const CHOOSER = {
  type: 'block',
  id: 'create',
  block: 'chooser@1',
  props: {
    title: 'What to create',
    options: [
      { id: 'learner', label: 'A learner', description: 'One person', icon: 'user', tone: 'brand', command: 'learner.create' },
      { id: 'cohorts', label: 'A group', icon: 'users', route: 'page.cohorts', args: { new: '1' } },
      { id: 'series', label: 'A change to a series', icon: 'calendar', tone: 'info', call: 'occurrences.edit', route: 'page.sessions', args: { edit: 'x' } },
    ],
  },
};
const withChooser = (f: any) => f.pages['page.learners'].layout.children.unshift(structuredClone(CHOOSER));
const docOf = (b: any, roles: string[], client = core.clients[0]) => compileScreen(b, { roles, size: 'large', client, locale: 'en', route: 'page.learners' }).doc as ScreenDoc;
const node = (doc: ScreenDoc, id: string) => {
  let out: any;
  walkDoc(doc.root, (n) => n.type === 'block' && n.id === id && (out = n));
  return out;
};

test('an option is sent only when its ref is allowed; a chooser with none left is not sent', () => {
  const t = 'oakridge-tutoring';
  const { bundle, errors } = bundleFor(t, withChooser);
  assert.deepEqual(errors, []);
  // manager: may create learners and open cohorts, may not make the series call
  assert.deepEqual(
    node(docOf(bundle, ['manager']), 'create')?.props.options.map((o: any) => o.id),
    ['learner', 'cohorts'],
  );
  // no option left: no chooser
  const none = bundleFor(t, (f) => {
    withChooser(f);
    f.pages['page.learners'].layout.children[0].props.options = [CHOOSER.props.options[2]];
  }).bundle;
  assert.equal(node(docOf(none, ['manager']), 'create'), undefined);
  // a route the reader may not open removes its option only
  const noCohorts = bundleFor(t, (f) => (withChooser(f), (f.cedar.roles.manager.queries = f.cedar.roles.manager.queries.filter((q: string) => !q.startsWith('q.cohorts'))))).bundle;
  assert.deepEqual(
    node(docOf(noCohorts, ['manager']), 'create')?.props.options.map((o: any) => o.id),
    ['learner'],
  );
  // labels are localised in place; a build without the block gets no chooser
  assert.equal(node(docOf(bundle, ['manager']), 'create').props.options[0].label, 'A learner');
  assert.equal(node(docOf(bundle, ['manager'], core.clients.find((c) => c.id === 'native-1.0')!), 'create')?.block === 'chooser@1', false);
});

test('schema: one target per option, at most 12 options, columns 1–4', () => {
  const s = BLOCK_PROPS['chooser@1'];
  const opt = (i: number) => ({ id: `o${i}`, label: 'x', route: 'page.x' });
  assert.equal(CHOOSER_MAX_OPTIONS, 12);
  assert.ok(s.safeParse({ options: Array.from({ length: 12 }, (_, i) => opt(i)) }).success);
  assert.ok(!s.safeParse({ options: Array.from({ length: 13 }, (_, i) => opt(i)) }).success);
  assert.ok(!s.safeParse({ options: [] }).success);
  assert.ok(!s.safeParse({ options: [{ id: 'a', label: 'x' }] }).success, 'no target');
  assert.ok(!s.safeParse({ options: [{ id: 'a', label: 'x', route: 'page.x', command: 'a.b' }] }).success, 'two targets');
  assert.ok(!s.safeParse({ options: [{ id: 'a', label: 'x', call: 'occurrences.edit' }] }).success, 'a call needs its form route');
  assert.ok(!s.safeParse({ options: [opt(1)], columns: 5 }).success);
});

test('renderer logic: malformed options are skipped, each option maps to the action it runs', () => {
  const shown = shownOptions([
    { id: 'a', label: 'A', route: 'page.a', args: { new: '1' } },
    { id: 'b', label: 'B', command: 'x.create' },
    { id: 'c', label: 'C', call: 'm.call', route: 'page.c' },
    { id: 'd', label: '', route: 'page.d' },
    { id: 'e', label: 'E' },
    { id: 'f', label: 'F', route: 'page.f', command: 'x.y' },
    null,
    'junk',
  ]);
  assert.deepEqual(
    shown.map((o) => o.id),
    ['a', 'b', 'c'],
  );
  assert.deepEqual(actionOf(shown[0]), { kind: 'route', route: 'page.a', args: { new: '1' }, label: 'A' });
  assert.deepEqual(actionOf(shown[1]), { kind: 'command', command: 'x.create', label: 'B' });
  assert.deepEqual(actionOf(shown[2]), { kind: 'route', route: 'page.c', label: 'C', call: 'm.call' });
  assert.deepEqual(shownOptions(undefined), []);
});
