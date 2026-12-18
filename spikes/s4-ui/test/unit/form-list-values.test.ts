// G-PCA-1: a records form's `values` take a list of options for a multi-select field (`modes: [in_person]`), as its
// start when laid out or fixed when not; the validator refuses a list on any other field and an item that is not one
// of the field's options; the renderers read it through `formValues`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { formValues, formKey } from '@s4/runtime';
import { bundleFor } from './helpers.ts';

const T = 'lumen-learning';
const withForm = (values: Record<string, unknown>, fields: unknown[] = ['first_name', 'last_name']) => (f: any) => {
  f.pages['page.person_new'] = {
    format: 'ui/1', id: 'page.person_new', route: '/people/new', title: { t: 'title.enrol' },
    layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'person', block: 'form@2', props: {
      entity: 'individual', mode: 'create', title: { t: 'title.enrol' }, command: 'learner.create', values,
      layout: [{ group: { t: 'sec.about' }, fields }] } }] },
  };
};
const codes = (values: Record<string, unknown>, fields?: unknown[]) =>
  bundleFor(T, withForm(values, fields)).errors.filter((e: any) => e.params?.node?.includes?.('person') || e.params?.field === 'modes' || e.params?.field === 'first_name').map((e: any) => `${e.code}:${e.params.field ?? ''}`);
const listCodes = (values: Record<string, unknown>, fields?: unknown[]) => codes(values, fields).filter((c) => /value_list|value_not_option|invalid|schema/.test(c));

test('G-PCA-1 a list of options sets a multi-select field, fixed or laid out', () => {
  assert.deepEqual(listCodes({ modes: ['in_person'] }), [], 'G-PCA-1: LIST VALUE accepted');
  assert.deepEqual(listCodes({ modes: ['in_person', 'remote'] }, ['first_name', 'last_name', 'modes']), [], 'laid out: the list is its start');
});

test('G-PCA-1 the validator refuses a list on a field that is no multi-select, and an item no option names', () => {
  assert.ok(codes({ first_name: ['Ada'] }).includes('ui.form.value_list_not_multiple:first_name'), 'G-PCA-1: LIST ONLY ON A MULTI-SELECT');
  assert.ok(codes({ modes: ['in_person', 'by_post'] }).includes('ui.form.value_not_option:modes'), 'G-PCA-1: LIST ITEMS ARE OPTIONS');
});

test('G-PCA-1 formValues reads bindings and keeps lists; the form key follows both', () => {
  const scope = { params: { site: 's-1' } };
  assert.deepEqual(formValues({ site_id: 'params.site', modes: ['in_person'], kind: '"learner"' }, scope), { site_id: 's-1', modes: ['in_person'], kind: 'learner' });
  const k = (v: any) => formKey({ entity: 'individual', mode: 'create', values: v }, scope);
  assert.notEqual(k({ modes: ['in_person'] }), k({ modes: ['remote'] }), 'a different list is a different form');
});

test('G-PCA-1 the walk still denies form values holding a binding the principal may not read', async () => {
  const { walkValue, DENY, FormProps } = (await import('@s4/schema')) as any;
  const values = FormProps.shape.values;
  assert.ok(values, 'the form schema exposes values');
  const deny = { ref: (kind: string, v: string) => !(kind === 'binding' && v === 'secret.field') };
  assert.equal(walkValue(values, { modes: ['in_person'], site_id: 'secret.field' }, deny), DENY, 'G-PCA-1: REFUSED BINDING DENIES THE VALUES');
  assert.deepEqual(walkValue(values, { modes: ['in_person'], site_id: 'params.site' }, deny), { modes: ['in_person'], site_id: 'params.site' }, 'readable values are kept, lists with them');
});
