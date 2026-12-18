// G-PCA-9: a membership's `scope` (the org units a scoped role manages) is a list of org-unit references, so an
// administration form may offer a multiple org-unit picker on it ("add a collaborator"). It was a bare uuid list
// naming no target: form@2 refused that picker (`ui.form.ref_needs_picker` / `ui.form.picker_multiple`).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { core, bundleFor } from './helpers.ts';

const T = 'lumen-learning';
const formWith = (field: unknown) => (f: any) => {
  f.pages['page.collaborator_new'] = {
    format: 'ui/1', id: 'page.collaborator_new', route: '/collaborators/new', title: { t: 'title.enrol' },
    layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'grant', block: 'form@2', props: {
      entity: 'membership', mode: 'create', title: { t: 'title.enrol' }, command: 'learner.create',
      layout: [{ group: { t: 'sec.about' }, fields: ['role', field] }] } }] },
  };
};
const codes = (field: unknown) => bundleFor(T, formWith(field)).errors.filter((e: any) => e.params?.field === 'scope').map((e: any) => e.code);

test('G-PCA-9 membership scope is a list of org-unit references in the record contract', () => {
  const scope = core.records.membership.fields.scope;
  assert.equal(scope.ref, 'org_unit', 'G-PCA-9: SCOPE NAMES ITS TARGET');
  assert.equal(scope.list, true, 'G-PCA-9: SCOPE IS A LIST');
});

test('G-PCA-9 a membership form takes a multiple org-unit picker on scope, and refuses a single one', () => {
  assert.deepEqual(codes({ field: 'scope', picker: { query: 'q.org_units.list', multiple: true } }), [], 'G-PCA-9: MULTIPLE SCOPE PICKER accepted');
  assert.ok(codes({ field: 'scope', picker: { query: 'q.org_units.list' } }).includes('ui.form.picker_multiple'), 'a single picker on a list');
  assert.ok(codes('scope').includes('ui.form.ref_needs_picker'), 'a list of references needs its picker');
});
