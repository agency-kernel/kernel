// k-form-help (G-PCW-9): what describes a form field, and the `help` a page may give one.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { BLOCK_PROPS } from '@s4/schema';
import { DOWNGRADERS } from '@s4/compiler';
import { describedIds, fieldHelp } from '@s4/runtime';

test('a field is described by its help, then its hint, then its error, and by nothing it does not have', () => {
  assert.equal(describedIds('f', { help: 'Why', hint: true, err: 'No' }), 'f-help f-hint f-err', 'HELP ORDER');
  assert.equal(describedIds('f', { help: 'Why', err: undefined }), 'f-help');
  assert.equal(describedIds('f', { help: undefined, hint: false, err: '' }), undefined);
});

test('the help is the page\'s text: a plain field name or an empty one has none', () => {
  assert.equal(fieldHelp({ field: 'phone', help: 'Why' }), 'Why');
  assert.deepEqual([fieldHelp('phone'), fieldHelp({ field: 'phone' }), fieldHelp({ field: 'phone', help: '' }), fieldHelp(undefined)], [undefined, undefined, undefined, undefined]);
});

test('a form field takes a translated help, and form@1 keeps it', () => {
  const form = (help: unknown) => ({ entity: 'learner', mode: 'create', command: 'learner.create', layout: [{ fields: [{ field: 'phone', help }] }] });
  assert.equal(BLOCK_PROPS['form@2'].safeParse(form({ t: 'title.learners' })).success, true);
  assert.equal(BLOCK_PROPS['form@2'].safeParse(form(3)).success, false);
  assert.deepEqual(DOWNGRADERS['form@2'](form('Why')).layout[0].fields, [{ field: 'phone', help: 'Why' }]);
});
