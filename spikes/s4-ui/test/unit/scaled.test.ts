// G63: integers of cents and of hundredths, shown and entered as decimals in two locales. Format and parse round-trip
// exactly (no float drift), a negative or a third decimal is refused, an empty input is null.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { formatValue, scaledInputText, scaledOf } from '@s4/runtime';
import { bundleFor } from './helpers.ts';
import { slotForm, withSlotForm } from '../minutes-fixture.ts';

const nb = (s: string) => s.replace(/[  ]/g, ' ');

test('money_cents shows cents in the tenant currency with two decimals, locale separators', () => {
  assert.equal(nb(formatValue(123450, 'money_cents', 'en', { currency: 'EUR' })), '€1,234.50');
  assert.equal(nb(formatValue(123450, 'money_cents', 'fr', { currency: 'EUR' })), '1 234,50 €');
  assert.equal(nb(formatValue(5, 'money_cents', 'fr', {})), '0,05', 'without a currency: the number, two decimals');
  assert.equal(formatValue('12.5', 'money_cents', 'en', {}), '12.5', 'a value that is not a whole number stays plain');
});

test('hundredths shows 150 as 1.5, locale separators', () => {
  assert.equal(formatValue(150, 'hundredths', 'en', {}), '1.5');
  assert.equal(formatValue(150, 'hundredths', 'fr', {}), '1,5');
  assert.equal(formatValue(1001, 'hundredths', 'en', {}), '10.01');
});

test('a typed decimal is parsed to the exact integer in each locale', () => {
  assert.equal(scaledOf('12.50', 'en'), 1250);
  assert.equal(scaledOf('1,234.5', 'en'), 123450);
  assert.equal(scaledOf('12,50', 'fr'), 1250);
  assert.equal(scaledOf('1 234,5', 'fr'), 123450);
  assert.equal(scaledOf('1 234,05', 'fr'), 123405);
  assert.equal(scaledOf('12.5', 'fr'), 1250, 'a dot marks the decimals in French too');
  assert.equal(scaledOf('0.29', 'en'), 29, 'no float drift (0.29 * 100 is 28.999…)');
  assert.equal(scaledOf('1.15', 'en'), 115);
  assert.equal(scaledOf('7', 'en'), 700);
});

test('empty is null; a negative, a third decimal or text is refused', () => {
  assert.equal(scaledOf('', 'en'), null);
  assert.equal(scaledOf('  ', 'fr'), null);
  for (const bad of ['-1', '-0,5', '1.234', '1,005', 'abc', '1.2.3', '12,5.0'])
    for (const l of ['en', 'fr']) if (!(l === 'en' && bad === '1,005')) assert.equal(scaledOf(bad, l), undefined, `${bad} (${l})`);
  // a group separator only between groups of three digits, before the decimals: a comma typed as a decimal mark in
  // English is refused, never dropped (it would write the amount 10 or 100 times too large)
  for (const bad of ['12,5', '12,50', '1,2', '1,23', '1,2345', ',5', '1,,234', '12 5', '1 23,5', '1234,567.5'])
    assert.equal(scaledOf(bad, 'en'), undefined, `G63: ${bad} (en) is not an amount`);
  for (const bad of ['1 2', '12 50', '1 2345,5']) assert.equal(scaledOf(bad, 'fr'), undefined, `G63: ${bad} (fr) is not an amount`);
  // decided: '1,005' in English is a grouping as written, one thousand and five
  assert.equal(scaledOf('1,005', 'en'), 100500);
  assert.equal(scaledOf('12,345,678.9', 'en'), 1234567890);
  assert.equal(scaledOf('1 234 567,89', 'fr'), 123456789);
});

test('the input text round-trips: what it shows parses back to the stored integer', () => {
  for (const l of ['en', 'fr'])
    for (const n of [0, 1, 29, 115, 1250, 123405, 99999999]) {
      assert.equal(scaledOf(scaledInputText(n, l, true), l), n, `money ${n} (${l})`);
      assert.equal(scaledOf(scaledInputText(n, l, false), l), n, `hundredths ${n} (${l})`);
    }
  assert.equal(scaledInputText(1250, 'fr', true), '12,50');
  assert.equal(scaledInputText(150, 'en', false), '1.5');
  assert.equal(scaledInputText(null, 'en', true), '');
});

test('the money_cents and hundredths widgets on a field that is not an int are refused, on an int field accepted', () => {
  for (const widget of ['money_cents', 'hundredths']) {
    const bad = bundleFor('oakridge-tutoring', (f) => {
      withSlotForm(f);
      slotForm(f).props.layout[0].fields[2] = { field: 'note', widget };
    }).errors;
    assert.ok(bad.some((e) => e.code === 'ui.form.widget_not_int' && e.params.field === 'note' && e.params.widget === widget), `${widget} on a text field (${JSON.stringify(bad)})`);
    const ok = bundleFor('oakridge-tutoring', (f) => {
      withSlotForm(f);
      slotForm(f).props.layout[0].fields[0] = { field: 'start_minute', widget };
    }).errors;
    assert.deepEqual(ok, [], `${widget} on an int field`);
  }
});
