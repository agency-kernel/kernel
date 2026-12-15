// x-decimal-ui: the `decimal` field type (a declared `rules.scale`, 0..6; numeric(18, scale) in the kernel; a JSON
// string with exactly the scale's decimals on the wire). Typed in two locales, read back as typed, never through a
// float and never rounded; the compiler's record contract carries the scale.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { decimalCanonical, decimalInput, decimalInputText, decimalOf, decimalScale, decimalText } from '@s4/runtime';
import { loadRecordContracts } from '../../compiler/src/load.ts';

const nb = (s: string | null) => (s ?? '').replace(/[  ]/g, ' ');

test('x-decimal-ui: a typed decimal is the canonical string at the scale, in English and French', () => {
  assert.equal(decimalOf('12.5', 'en', 2), '12.50');
  assert.equal(decimalOf('12,5', 'fr', 2), '12.50');
  assert.equal(decimalOf('1,234.5', 'en', 2), '1234.50');
  assert.equal(decimalOf('1 234,5', 'fr', 2), '1234.50');
  assert.equal(decimalOf('-0.5', 'en', 1), '-0.5', 'a negative is a value (the kernel checks min)');
  assert.equal(decimalOf('-0', 'en', 2), '0.00', 'no negative zero');
  assert.equal(decimalOf('007', 'en', 0), '7', 'scale 0: no decimal point, no leading zero');
  assert.equal(decimalOf('0.123456', 'en', 6), '0.123456', 'scale 6');
  assert.equal(decimalOf('0.29', 'en', 2), '0.29', 'no float drift');
  assert.equal(decimalOf('123456789012345678', 'en', 0), '123456789012345678', 'eighteen digits, exact');
  assert.equal(decimalOf('1234567890123456.7', 'en', 2), '1234567890123456.70', 'sixteen and two: eighteen digits');
  assert.equal(decimalOf('', 'en', 2), null, 'empty is null');
  assert.equal(decimalOf('  ', 'fr', 2), null);
});

test('x-decimal-ui: more decimals than the scale, too many digits or text is not a value, never rounded', () => {
  for (const [t, l, s] of [
    ['12.505', 'en', 2],
    ['12,505', 'fr', 2],
    ['1.5', 'en', 0],
    ['0.1234567', 'en', 6],
    ['1234567890123456789', 'en', 0],
    ['12345678901234567.7', 'en', 2],
    ['12,5', 'en', 2],
    ['1.2.3', 'en', 2],
    ['abc', 'fr', 2],
    ['1e3', 'en', 2],
    ['--1', 'en', 2],
  ] as const)
    assert.equal(decimalOf(t, l, s), undefined, `x-decimal-ui: ${t} (${l}, scale ${s}) is not a value`);
});

test('x-decimal-ui: an input holds the value, null, or the text the server refuses for that field', () => {
  assert.equal(decimalInput('12,5', 'fr', 2), '12.50');
  assert.equal(decimalInput('', 'fr', 2), null);
  assert.equal(decimalInput('12,505', 'fr', 2), '12.505', 'a third decimal: its digits, so the kernel answers field.decimal_scale');
  assert.equal(decimalInput('12,', 'en', 2), '12,', 'not a number: the text as typed (field.decimal_invalid), never an older value');
});

test('x-decimal-ui: a served value reads back in the input and for display, every digit kept', () => {
  assert.equal(decimalCanonical('12.5', 2), '12.50');
  assert.equal(decimalCanonical(12, 2), '12.00', 'an integer JSON number is accepted');
  assert.equal(decimalCanonical(12.5, 2), null, 'a float is never read as a decimal');
  assert.equal(decimalInputText('1234.50', 'fr', 2), '1234,50');
  assert.equal(decimalInputText('1234.50', 'en', 2), '1234.50');
  assert.equal(decimalInputText(null, 'en', 2), '');
  assert.equal(decimalInputText('n/a', 'en', 2), 'n/a', 'not a decimal: shown as served');
  assert.equal(nb(decimalText('1234.50', 'en', 2)), '1,234.50');
  assert.equal(nb(decimalText('1234.50', 'fr', 2)), '1 234,50');
  assert.equal(nb(decimalText('-1234567890123456.78', 'en', 2)), '-1,234,567,890,123,456.78', 'past a float, exact');
  assert.equal(decimalText('abc', 'en', 2), null);
  for (const l of ['en', 'fr'])
    for (const v of ['0.00', '-3.10', '1234.56', '999999999999999.99'])
      assert.equal(decimalOf(decimalInputText(v, l, 2), l, 2), v, `round trip ${v} (${l})`);
});

test('x-decimal-ui: a scale is a whole number from 0 to 6', () => {
  assert.equal(decimalScale({ scale: 2 }), 2);
  assert.equal(decimalScale({ scale: 0 }), 0);
  for (const s of [7, -1, 1.5, '2', null, undefined]) assert.equal(decimalScale({ scale: s }), null, `scale ${String(s)}`);
  assert.equal(decimalScale(undefined), null);
});

test("x-decimal-ui: the compiler's record contract carries a decimal field's scale", () => {
  const dir = mkdtempSync(join(tmpdir(), 'decimal-packs-'));
  mkdirSync(join(dir, 'p', 'blueprints'), { recursive: true });
  writeFileSync(
    join(dir, 'p', 'blueprints', 'budget.yaml'),
    'entity: budget\nfields:\n  - { name: amount, type: decimal, rules: { scale: 2, min: "0.00" } }\n  - { name: units, type: int }\n',
  );
  const c = loadRecordContracts(dir).budget;
  assert.equal(c.fields.amount.type, 'decimal');
  assert.equal(c.fields.amount.scale, 2, 'x-decimal-ui: the scale of a decimal field');
  assert.equal(c.fields.units.scale, null, 'no scale on another type');
});
