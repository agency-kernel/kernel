// mode-switch@1 (Phase 1): modes are explicit routes, each option pruned like any route reference: a principal
// keeps only the options whose route they may open. The catalogue cases parse; props stay closed.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { compileScreen } from '@s4/compiler';
import { BLOCK_PROPS } from '@s4/schema';
import { isCurrent, optionArgs, shownOptions } from '../../web/src/blocks/mode-switch/logic.ts';
import { bundleFor, core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const web = core.clients.find((c) => c.id === 'web-1')!;

test('every mode-switch catalogue case is valid; options are two to five, props closed', () => {
  const cases = parse(readFileSync(join(SPIKE, 'web/src/blocks/mode-switch/examples.yaml'), 'utf8')).cases;
  for (const c of cases) assert.ok(BLOCK_PROPS['mode-switch@1'].safeParse(c.node.props).success, c.id);
  const opt = { label: 'x', route: 'page.a' };
  assert.equal(BLOCK_PROPS['mode-switch@1'].safeParse({ label: 'x', options: [opt] }).success, false, 'one option is no switch');
  assert.equal(BLOCK_PROPS['mode-switch@1'].safeParse({ label: 'x', options: [opt, { ...opt, when: 'true' }] }).success, false, 'no hidden condition');
});

const modes = {
  type: 'block',
  id: 'modes',
  block: 'mode-switch@1',
  props: {
    label: 'View',
    options: [
      { label: 'List', route: 'page.sessions' },
      { label: 'Calendar', route: 'page.calendar' },
      { label: 'Learners', route: 'page.learners' },
    ],
  },
};
function options(roles: string[]): string[] {
  const { bundle, errors } = bundleFor('oakridge-tutoring', (f: any) => f.pages['page.sessions'].layout.children.unshift(structuredClone(modes)));
  assert.deepEqual(errors, []);
  const doc: any = compileScreen(bundle, { roles, size: 'expanded', client: web, locale: 'en', route: 'page.sessions' }).doc;
  return (doc.root.children.find((n: any) => n.id === 'modes')?.props.options ?? []).map((o: any) => o.route);
}

test('each option is pruned like a route: a principal keeps only the modes they may open', () => {
  assert.deepEqual(options(['coordinator']), ['page.sessions', 'page.calendar', 'page.learners']);
  assert.deepEqual(options(['tutor']), ['page.sessions', 'page.calendar'], 'a tutor gets no option to the learners page');
});

test('the current option is the open route with equal arguments; fewer than two options draw nothing', () => {
  const o = { label: 'Remote', route: 'page.sessions', args: { mode: '"remote"' } };
  const args = optionArgs(o, {});
  assert.deepEqual(args, { mode: 'remote' });
  assert.equal(isCurrent(o, 'page.sessions', { mode: 'remote' }, args), true);
  assert.equal(isCurrent(o, 'page.sessions', { mode: 'in_person' }, args), false);
  assert.equal(isCurrent(o, 'page.calendar', { mode: 'remote' }, args), false);
  assert.deepEqual(shownOptions([o]), []);
  assert.equal(shownOptions([o, { ...o, label: 'In person' }]).length, 2);
  assert.deepEqual(shownOptions([o, { route: 'page.x' }]), [], 'a malformed option is not drawn');
});
