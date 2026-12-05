// Minutes after local midnight (G62): the `minutes` format shows an int of wall-clock minutes as a 24-hour HH:MM and
// leaves anything that is not a minute of the day as it is; the time input's parse is its inverse; the `minutes`
// widget is refused on a field that is not an int.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { formatValue, minutesInput, minutesOf, minutesText } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';
import { slotForm, withSlotForm } from '../minutes-fixture.ts';

const TENANT = 'oakridge-tutoring';
const client = core.clients.find((c) => c.id === 'web-1')!;

test('the minutes format shows a minute of the day as HH:MM, in every locale', () => {
  for (const locale of ['en', 'fr', 'en-US']) {
    assert.equal(formatValue(1050, 'minutes', locale), '17:30', 'G62: 1050 minutes after midnight shows as 17:30');
    assert.equal(formatValue(0, 'minutes', locale), '00:00', 'midnight');
    assert.equal(formatValue(1439, 'minutes', locale), '23:59', 'the last minute of the day');
    assert.equal(formatValue(545, 'minutes', locale), '09:05', 'hours and minutes are two digits');
  }
  assert.equal(formatValue(1440, 'minutes', 'en'), '24:00', 'an end at midnight is the end of the day');
  assert.equal(formatValue('1050', 'minutes', 'en'), '17:30', 'an integer sent as text');
});

test('a value that is not a minute of the day is shown as it is, never as a time', () => {
  assert.equal(formatValue(-1, 'minutes', 'en'), '-1', 'G62: a negative value is shown as it is, never as a time');
  assert.equal(formatValue(1441, 'minutes', 'en'), '1441', 'past the end of the day');
  assert.equal(formatValue(2000, 'minutes', 'en'), '2000', 'well past the day');
  assert.equal(formatValue(90.5, 'minutes', 'en'), '90.5', 'a fraction of a minute');
  assert.equal(formatValue('soon', 'minutes', 'en'), 'soon', 'not a number');
  assert.equal(formatValue(null, 'minutes', 'en'), '—', 'empty');
  for (const v of [-1, 1441, 90.5, 'x', '', null, undefined, true]) assert.equal(minutesText(v), null, `${String(v)} is no time of day`);
});

test('the time input writes back the minutes it shows', () => {
  assert.equal(minutesOf('00:00'), 0);
  assert.equal(minutesOf('17:30'), 1050);
  assert.equal(minutesOf('23:59'), 1439);
  assert.equal(minutesOf('17:30:00'), 1050, 'a time input with seconds');
  assert.equal(minutesOf('9:05'), 545, 'a one-digit hour typed');
  assert.equal(minutesOf('24:00'), 1440, 'the end of the day');
  assert.equal(minutesOf(''), null, 'a cleared input is null');
  assert.equal(minutesOf('  '), null, 'blank is null');
  for (const t of ['24:01', '25:00', '12:60', '17', '17:3', '17:30:15', 'abc', '-1:00']) assert.equal(minutesOf(t), undefined, `G62: ${t} is not a time of day`);
  for (let n = 0; n <= 1440; n++) assert.equal(minutesOf(minutesText(n)!), n, `${n} round-trips`);
});

test('a typed field holds the minutes, null when cleared, else the text as typed: never older minutes', () => {
  assert.equal(minutesInput('18:15'), 1095);
  assert.equal(minutesInput(''), null);
  for (const t of ['18:1', '25:00', '17', '7.30']) assert.equal(minutesInput(t), t, `G62: ${t} is held as typed, for the server to refuse`);
});

test('the minutes widget is valid on an int field and kept in the compiled form', () => {
  const { bundle, errors } = bundleFor(TENANT, (f) => withSlotForm(f));
  assert.deepEqual(errors, []);
  const doc = compileScreen(bundle, { roles: ['coordinator'], size: 'expanded', client, locale: 'en', route: 'page.learners' }).doc as any;
  assert.ok(JSON.stringify(doc).includes('{"field":"start_minute","widget":"minutes"}'), 'the compiled form keeps the widget');
});

test('the minutes widget on a field that is not an int is refused', () => {
  const { errors } = bundleFor(TENANT, (f) => {
    withSlotForm(f);
    slotForm(f).props.layout[0].fields[2] = { field: 'note', widget: 'minutes' };
  });
  assert.ok(errors.some((e) => e.code === 'ui.form.widget_not_int' && e.params.field === 'note'), `G62: the minutes widget on a text field is refused (${JSON.stringify(errors)})`);
});

test('the minutes widget on a field the entity does not declare (a command input) is refused', () => {
  const { errors } = bundleFor(TENANT, (f) => {
    withSlotForm(f);
    slotForm(f).props.layout[0].fields.push({ field: 'valid_hours', widget: 'minutes' });
  });
  assert.ok(errors.some((e) => e.code === 'ui.form.widget_not_int' && e.params.field === 'valid_hours'), `G62: the minutes widget off an int field of the entity is refused (${JSON.stringify(errors)})`);
});
