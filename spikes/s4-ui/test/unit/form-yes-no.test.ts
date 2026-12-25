// k-form-yes-no (G-PCW-20): the booleans a form's yes/no fields hold, by what the form writes.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { yesNoOf, yesNoValues } from '../../web/src/inputs/yes-no-logic.ts';

const f = (name: string, required: boolean, nullable = !required, type = 'bool') => ({ name, type, nullable, required, label: name, rules: {}, options: [] });
const META = { entity: 'person', fields: [f('swims', true), f('photos', false), f('news', false, false), f('city', true, false, 'text')], commands: { close: { inputs: [f('sure', true), f('told', false)] } } } as any;
const ALL = ['swims', 'photos', 'news', 'city'];

test('k-form-yes-no: only what a create or a command must send starts at "no"', () => {
  assert.deepEqual(yesNoValues(META, { mode: 'create' }, ALL, {}), { swims: false }, 'YES NO START: an optional or a defaulted field is answered for the user');
  // an edit whose record is not read yet, or whose field the caller may not see
  assert.deepEqual(yesNoValues(META, { mode: 'edit', command: 'person.update' }, ALL, {}), {}, 'YES NO EDIT: a value nobody read is written as "no"');
  assert.deepEqual(yesNoValues(META, { mode: 'command', command: 'person.close' }, ['sure', 'told', 'swims'], {}), { sure: false }, 'YES NO COMMAND');
  assert.deepEqual(yesNoValues(null, { mode: 'create' }, ALL, {}), {}, 'no metadata yet');
});

test('k-form-yes-no: a value given as text is a boolean, any other text is none', () => {
  assert.deepEqual(yesNoValues(META, { mode: 'create' }, ALL, { swims: 'true', photos: 'false', news: null, city: 'true' }), { swims: true, photos: false, news: null, city: 'true' }, 'YES NO TEXT');
  assert.equal(yesNoOf('yes'), null);
  // what is no yes/no stays as given, on one to send and on an optional one, so the server refuses it at the field
  for (const v of ['1', 'yes', 'TRUE', 'True', ' true', 0, 1])
    assert.deepEqual(yesNoValues(META, { mode: 'create' }, ALL, { swims: v, photos: v }), { swims: v, photos: v }, `YES NO GIVEN: ${JSON.stringify(v)} was changed`);
  for (const v of [null, undefined, '']) assert.equal(yesNoValues(META, { mode: 'create' }, ALL, { swims: v }).swims, false, 'YES NO EMPTY');
});
