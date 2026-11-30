// Collapsible detail sections (Phase 1): `collapsed` is a boolean, it reaches the compiled
// document, and the catalogue cases parse.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { compileScreen } from '@s4/compiler';
import { BLOCK_PROPS } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');

test('every detail catalogue case is valid; collapsed is a boolean only', () => {
  const cases = parse(readFileSync(join(SPIKE, 'web/src/blocks/detail/examples.yaml'), 'utf8')).cases;
  for (const c of cases) assert.ok(BLOCK_PROPS['detail@1'].safeParse(c.node.props).success, c.id);
  assert.equal(BLOCK_PROPS['detail@1'].safeParse({ sections: [{ label: 'x', fields: [], collapsed: 'maybe' }] }).success, false);
});

test('a section\'s collapsed reaches the compiled document', () => {
  const web = core.clients.find((c) => c.id === 'web-1')!;
  const { bundle, errors } = bundleFor('northwind-care', (f: any) => (f.pages['page.me'].layout.children[0].props.sections[1].collapsed = true));
  assert.deepEqual(errors, []);
  const doc: any = compileScreen(bundle, { roles: ['carer'], size: 'expanded', client: web, locale: 'en', route: 'page.me' }).doc;
  const profile = doc.root.children.find((n: any) => n.id === 'profile');
  assert.equal(profile.props.sections[1].collapsed, true);
  assert.equal(profile.props.sections[0].collapsed, undefined);
});
