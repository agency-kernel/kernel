// `picker.distinct_in_repeat` (ADR 035): in one form per row of a repeat, a picker leaves out what the same field holds
// in the other rows, saved or typed (a first, a second, a third choice of one list).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { distinctFields } from '@s4/runtime';
import { FormField } from '@s4/schema';
import { bundleFor } from './helpers.ts';

const field = (picker: object) => ({ field: 'site_id', picker: { query: 'q.org_units.list', ...picker } });
test('only a picker of one reference takes it', () => {
  assert.ok(FormField.safeParse(field({ distinct_in_repeat: true })).success);
  for (const more of [{ multiple: true }, { send: 'actor_id' }, { create: { command: 'org_unit.create', field: 'name' } }]) assert.ok(!FormField.safeParse(field({ distinct_in_repeat: true, ...more })).success, `DISTINCT WITH ${Object.keys(more)}: accepted and never applied`);
  assert.deepEqual(distinctFields([{ fields: ['notes', field({}), { ...field({ distinct_in_repeat: true }), field: 'other_id' }] }, {}]), ['other_id']);
});

test('outside a repeat there are no other rows', () => {
  const page = (inside: boolean) => {
    const props = { entity: 'learner', mode: 'create', command: 'learner.create', layout: [{ fields: ['first_name', 'last_name', field({ distinct_in_repeat: true })] }], ...(inside ? { item_title: 'last_name' } : {}) };
    const block = { type: 'block', id: 'one', block: 'form@2', props };
    const b = bundleFor('oakridge-tutoring', (f: any) => {
      f.pages['page.learners'] = { format: 'ui/1', id: 'page.learners', route: '/learners', title: { t: 'title.new' }, params: f.pages['page.learners'].params, data: { all: { query: 'q.learners.list' } }, layout: { type: 'stack', id: 'root', children: [inside ? { type: 'repeat', id: 'each', source: 'all', template: block } : block] } };
    });
    return b.errors.filter((e: any) => e.code === 'ui.form.not_in_repeat').map((e: any) => e.params);
  };
  assert.deepEqual(page(true), []);
  assert.deepEqual(page(false), [{ node: 'one', field: 'site_id' }], 'DISTINCT OUTSIDE: a setting that does nothing was accepted');
});
