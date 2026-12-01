// A filter panel field emits the one operator its widget kind maps to (FILTER_PANEL_OP): the validator refuses a kind
// whose operator the field's list contract does not serve, as it refuses a filter bar's chosen operators. Without
// this, the widget would only render nothing at run time.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { bundleFor } from './helpers.ts';

const panel = (fields: any[]) => (f: any) =>
  f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['list'], fields } });

test("a panel widget whose kind's operator the field does not serve is refused at build", () => {
  const ok = bundleFor('oakridge-tutoring', panel([{ field: 'birth_date', kind: 'date_range' }, { field: 'level', kind: 'chips' }]));
  assert.deepEqual(ok.errors, []);
  // a yes/no switch emits `eq`; a date takes ranges and spans only
  const bad = bundleFor('oakridge-tutoring', panel([{ field: 'birth_date', kind: 'yes_no' }, { field: 'level', kind: 'date_range' }])).errors.filter((e) => e.code === 'ui.filter.bad_operator');
  assert.deepEqual(bad.map((e) => `${e.params.field}:${e.params.op}`).sort(), ['birth_date:eq', 'level:range']);
});
