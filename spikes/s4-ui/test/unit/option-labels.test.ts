// A list's own wording of option and state values (G-PCA-21): `option_labels` on table@1/table@2, by field then value,
// over the entity's labels, for its cells, cards and filters and for a filter panel or bar targeting it. The values
// themselves never change; a value the map lacks keeps the entity's label.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { TableProps } from '@s4/schema';
import { relabelMeta, type EntityMeta } from '@s4/runtime';
import { targetNode } from '../../web/src/blocks/filter-panel/logic.ts';
import { bundleFor, core } from './helpers.ts';

const META: EntityMeta = {
  entity: 'learner',
  label: 'Learner',
  status_field: 'status',
  states: [{ value: 'active', label: 'Active' }, { value: 'archived', label: 'Archived' }],
  fields: [
    { name: 'gender', type: 'text', options: [{ value: 'female', label: 'Female' }, { value: 'male', label: 'Male' }] } as any,
    { name: 'status', type: 'text', options: [] } as any,
    { name: 'mode', type: 'text', options: [{ value: 'remote', label: 'Remote' }] } as any,
  ],
  commands: {},
};

test('relabelMeta words the named values its own way and keeps every other label and every value', () => {
  const m = relabelMeta(META, { gender: { female: 'Girl', male: 'Boy' }, status: { active: 'Supported' } })!;
  assert.deepEqual(m.fields[0].options, [{ value: 'female', label: 'Girl' }, { value: 'male', label: 'Boy' }]);
  assert.deepEqual(m.states, [{ value: 'active', label: 'Supported' }, { value: 'archived', label: 'Archived' }], 'a state the map lacks keeps its label');
  assert.equal(m.fields[2], META.fields[2], 'a field the map does not name is untouched');
  assert.deepEqual(META.fields[0].options[0], { value: 'female', label: 'Female' }, 'the entity metadata itself is not changed');
  assert.equal(relabelMeta(META, undefined), META);
  assert.equal(relabelMeta(META, {}), META);
  assert.equal(relabelMeta(null, { gender: { female: 'Girl' } }), null);
  assert.deepEqual(relabelMeta(META, { gender: { female: '' } })!.fields[0].options[0].label, 'Female', 'an empty label keeps the entity\'s');
});

test('option_labels is a map of maps of labels; the compiler translates each label', () => {
  const ok = (v: unknown) => TableProps.safeParse({ query: 'q.learners.list', columns: ['a'], option_labels: v }).success;
  assert.ok(ok({ level: { primary: 'Elementary', high: { t: 'nav.planning' } } }));
  assert.ok(!ok({ level: 'Elementary' }), 'a field maps values, not one label');
  assert.ok(!ok({ level: { primary: 3 } }));
  const web = core.clients.find((c) => c.id === 'web-1')!;
  const { bundle, errors } = bundleFor('oakridge-tutoring', (f: any) => {
    const list = f.pages['page.learners'].layout.children.find((n: any) => n.id === 'list');
    list.props.option_labels = { level: { primary: 'Elementary', high: { t: 'title.learners' } }, status: { archived: 'Left' } };
  });
  assert.deepEqual(errors, []);
  const doc: any = compileScreen(bundle, { roles: ['manager'], size: 'expanded', client: web, locale: 'en', route: 'page.learners' }).doc;
  const list = targetNode(doc.root, 'list')!;
  assert.equal(list.props.option_labels.level.primary, 'Elementary');
  assert.equal(typeof list.props.option_labels.level.high, 'string', 'a { t: key } label arrives as text');
  assert.notEqual(list.props.option_labels.level.high, 'title.learners');
  assert.equal(list.props.option_labels.status.archived, 'Left');
});
