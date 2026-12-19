// G-PCA-14: import@1's fixed `values` take a list of options for a multi-select field (`modes: [in_person]`), as
// records forms do since G-PCA-1; the validator refuses a list on any other field and an item no option names; a
// CSV cell of a multi-select field names several choices (split on ";", "," or "|") and is sent as a list.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ImportProps } from '@s4/schema';
import { mapRows } from '../../web/src/blocks/import/csv.ts';
import { bundleFor } from './helpers.ts';

const T = 'lumen-learning';
const withImport = (values: Record<string, unknown>) => (f: any) => {
  // the pupils import creates individuals: the tenant offers that create command
  f.tenant.commands = [...(f.tenant.commands ?? []), 'individual.create'];
  f.pages['page.people_import'] = {
    format: 'ui/1', id: 'page.people_import', route: '/people/import', title: { t: 'title.enrol' },
    layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'people_import', block: 'import@1', props: {
      command: 'individual.create', fields: ['first_name', 'last_name', 'modes'], values } }] },
  };
};
const codes = (values: Record<string, unknown>) =>
  bundleFor(T, withImport(values)).errors.filter((e: any) => String(e.params?.node ?? '').includes('people_import')).map((e: any) => `${e.code}:${e.params.field ?? ''}`);

test('G-PCA-14 an import fixes a multi-select field with a list of its options', () => {
  assert.ok(ImportProps.safeParse({ command: 'individual.create', fields: ['first_name'], values: { modes: ['in_person'], site_id: 'params.site' } }).success, 'G-PCA-14: LIST VALUE IN THE SCHEMA');
  assert.deepEqual(codes({ modes: ['in_person'] }), [], 'G-PCA-14: LIST VALUE accepted');
});

test('G-PCA-14 the validator refuses a list on a field that is no multi-select, and an item no option names', () => {
  assert.ok(codes({ first_name: ['Ada'] }).includes('ui.import.value_list_not_multiple:first_name'), 'G-PCA-14: LIST ONLY ON A MULTI-SELECT');
  assert.ok(codes({ modes: ['in_person', 'by_post'] }).includes('ui.import.value_not_option:modes'), 'G-PCA-14: LIST ITEMS ARE OPTIONS');
});

const META = {
  entity: 'individual',
  fields: [
    { name: 'first_name', type: 'text', label: 'First name', options: [] },
    { name: 'modes', type: 'json', label: 'Modes', options: [{ value: 'in_person', label: 'In person' }, { value: 'remote', label: 'Remote' }] },
  ],
} as any;

test('G-PCA-14 a multi-select cell names several choices and is sent as a list; an unknown one leaves its row out', () => {
  const m = mapRows([['First name', 'Modes'], ['Ada', 'In person; remote'], ['Bea', 'Remote|remote'], ['Cy', 'by post']], ['first_name', 'modes'], META, {}, 50);
  assert.deepEqual(m.items.map((x) => x.fields), [{ first_name: 'Ada', modes: ['in_person', 'remote'] }, { first_name: 'Bea', modes: ['remote'] }], 'G-PCA-14: CELL SENT AS A LIST');
  assert.deepEqual(m.problems.map((p) => `${p.code}:${p.params.value}`), ['import.value_not_option:by post'], 'G-PCA-14: UNKNOWN CHOICE REPORTED');
});

test('G-PCA-14 a fixed list goes with every row and wins over the file', () => {
  const m = mapRows([['First name'], ['Ada']], ['first_name', 'modes'], META, { modes: ['in_person'] }, 50);
  assert.deepEqual(m.items[0].fields, { first_name: 'Ada', modes: ['in_person'] }, 'G-PCA-14: FIXED LIST SENT');
});

test('#142 a label holding a comma is named whole; a cell of separators alone leaves the field out', () => {
  const meta = { ...META, fields: [META.fields[0], { ...META.fields[1], options: [...META.fields[1].options, { value: 'remote_evenings', label: 'Remote, evenings' }] }] };
  const m = mapRows(
    [['First name', 'Modes'], ['Ada', 'Remote, evenings; In person'], ['Bea', 'in_person, remote'], ['Cy', ';;'], ['Di', 'Remote, by post']],
    ['first_name', 'modes'], meta, {}, 50,
  );
  const by = (n: string) => m.items.find((x) => x.fields.first_name === n)?.fields;
  assert.deepEqual(by('Ada'), { first_name: 'Ada', modes: ['remote_evenings', 'in_person'] }, '#142: A LABEL WITH A COMMA IS NAMED WHOLE');
  assert.deepEqual(by('Bea'), { first_name: 'Bea', modes: ['in_person', 'remote'] }, '#142: A COMMA STILL SPLITS PLAIN CHOICES');
  assert.deepEqual(by('Cy'), { first_name: 'Cy' }, '#142: SEPARATORS ALONE LEAVE THE FIELD OUT');
  assert.deepEqual(m.problems.map((p) => `${p.code}:${p.params.value}`), ['import.value_not_option:by post'], '#142: A COMMA SPLITS WHERE NO OPTION IS NAMED WHOLE');
});
