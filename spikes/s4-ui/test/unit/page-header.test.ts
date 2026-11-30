// page-header@1 (Phase 1): the catalogue cases parse, the title and subtitle are localised, and the header's actions
// are pruned per principal like every other action (a role without the command gets no button).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { compileScreen } from '@s4/compiler';
import { BLOCK_PROPS } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const web = core.clients.find((c) => c.id === 'web-1')!;
const old = core.clients.find((c) => c.id === 'native-1.0')!;

test('every catalogue case of page-header@1 is valid props', () => {
  const cases = parse(readFileSync(join(SPIKE, 'web/src/blocks/page-header/examples.yaml'), 'utf8')).cases;
  assert.ok(cases.length >= 3);
  for (const c of cases) assert.ok(BLOCK_PROPS['page-header@1'].safeParse(c.node.props).success, c.id);
  assert.equal(BLOCK_PROPS['page-header@1'].safeParse({ title: 'x', colour: 'red' }).success, false, 'closed props');
});

const header = {
  type: 'block',
  id: 'hdr',
  block: 'page-header@1',
  props: { title: { t: 'title.learners' }, subtitle: 'Everyone enrolled', icon: 'graduation-cap' },
  actions: [{ command: 'learner.create', presentation: 'button' }],
};
function compiled(roles: string[], client = web) {
  const { bundle, errors } = bundleFor('oakridge-tutoring', (f: any) => f.pages['page.learners'].layout.children.unshift(structuredClone(header)));
  assert.deepEqual(errors, []);
  const doc: any = compileScreen(bundle, { roles, size: 'expanded', client, locale: 'en', route: 'page.learners' }).doc;
  return doc.root.children.find((n: any) => n.id === 'hdr');
}

test('the header is localised and its actions are pruned per principal', () => {
  const m = compiled(['manager']);
  assert.equal(m.block, 'page-header@1');
  assert.equal(typeof m.props.title, 'string');
  assert.notEqual(m.props.title, 'title.learners', 'the label is resolved');
  assert.equal(m.props.icon, 'graduation-cap');
  assert.deepEqual(m.actions.map((a: any) => a.command), ['learner.create'], 'a manager may create learners');
  assert.deepEqual(compiled(['coordinator']).actions, [], 'a coordinator may not: no button');
});

test('a client without the block gets the update notice, never the header\'s actions', () => {
  const n = compiled(['manager'], old);
  assert.equal(n.block, 'notice@1');
  assert.deepEqual(n.actions, []);
});
