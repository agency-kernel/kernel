// The formats and tones registries (runtime/src/registry): one entry per format name, the fallback rule for unknown
// formats and values, the tenant's declared currency, and tones that are names mapped to colour tokens.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { FORMAT_NAMES, FORMATS, formatHref, formatOf, formatValue, pillTone, TONE_NAMES, TONE_TOKENS, toneCssVar, toneFor, toneOf, toneValue } from '@s4/runtime';

test('every format name has one entry with a catalogue example that formats to text', () => {
  assert.deepEqual(Object.keys(FORMATS).sort(), [...FORMAT_NAMES].sort());
  for (const n of FORMAT_NAMES) {
    const t = formatValue(FORMATS[n].example, n, 'en', { currency: 'USD' });
    assert.ok(t && t !== '—' && !t.includes('[object') && !t.includes('NaN') && !t.includes('Invalid'), `${n}: ${t}`);
  }
});

test('empty values, unknown formats and unreadable values show plain text, never an error', () => {
  for (const n of [...FORMAT_NAMES, undefined, 'nope', '__proto__', 'constructor']) {
    for (const v of [null, undefined, '']) assert.equal(formatValue(v, n, 'en'), '—', `${String(n)} ${String(v)}`);
  }
  assert.equal(formatOf('nope'), null);
  assert.equal(formatOf('toString'), null);
  assert.equal(formatValue('x', 'nope', 'en'), 'x');
  assert.equal(formatValue(['a', 'b'], undefined, 'en'), 'a, b');
  for (const n of ['number', 'integer', 'count', 'percent', 'progress', 'hours', 'currency', 'ratio']) assert.equal(formatValue('abc', n, 'en'), 'abc', n);
  for (const n of ['date', 'datetime', 'datetime-short', 'time', 'when']) assert.equal(formatValue('not a date', n, 'en'), 'not a date', n);
  assert.equal(formatValue({ a: 1 }, 'text', 'en'), '', 'an object never reads [object Object]');
  assert.equal(formatValue(5, 'integer', 'not a locale!'), '5', 'a locale Intl refuses falls back to plain text');
});

test('the existing formats keep their output', () => {
  assert.equal(formatValue(1.25, 'hours', 'en'), '1.3 h');
  assert.equal(formatValue(0.25, 'percent', 'en'), '25%');
  assert.equal(formatValue(1234.4, 'integer', 'en'), '1,234');
  assert.equal(formatValue('2026-12-01T09:30:00Z', 'time', 'en-GB', 'UTC'), '09:30');
  assert.equal(formatValue('2026-12-01T09:30:00Z', 'time', 'en-GB', { zone: 'Europe/Paris' }), '10:30', 'the record\'s zone, options form');
  assert.equal(formatValue(true, 'check', 'en'), '✓');
  assert.equal(formatValue(0, 'check', 'en'), '○');
});

test('currency uses the declared currency, and a plain number when none is declared', () => {
  assert.equal(formatValue(1250, 'currency', 'en', { currency: 'USD' }), '$1,250.00');
  assert.equal(formatValue(1250, 'currency', 'en-GB', { currency: 'GBP' }), '£1,250.00');
  assert.equal(formatValue(1250, 'currency', 'en'), '1,250.00', 'no symbol is guessed');
  assert.equal(formatValue(1250, 'currency', 'en', { currency: 'usd' }), '1,250.00', 'a malformed code is not declared');
});

test('the new formats', () => {
  assert.equal(formatValue([3, 5], 'ratio', 'en'), '3 / 5');
  assert.equal(formatValue({ part: 1, whole: 4 }, 'ratio', 'en'), '1 / 4');
  assert.equal(formatValue(1.7, 'progress', 'en'), '100%', 'progress is clamped');
  assert.equal(formatValue({ first_name: 'Ada', last_name: 'Example' }, 'person', 'en'), 'Ada Example');
  assert.equal(formatValue({ display_name: 'A. Example' }, 'person', 'en'), 'A. Example');
  assert.equal(formatValue({ name: 'Ada', email: 'ada@example.test' }, 'contact', 'en'), 'Ada · ada@example.test');
  const now = new Date('2026-12-01T12:00:00Z');
  assert.equal(formatValue('2026-12-01T09:30:00Z', 'when', 'en-GB', { now }).length < formatValue('2026-11-20T09:30:00Z', 'when', 'en-GB', { now }).length, true, 'today shows the time alone');
});

test('tones are names mapped to colour tokens; values pick them only through a config map', () => {
  assert.deepEqual(Object.keys(TONE_TOKENS).sort(), [...TONE_NAMES].sort());
  for (const t of TONE_NAMES) assert.match(toneCssVar(t), /^var\(--[a-z0-9-]+(, var\(--[a-z0-9-]+\))?\)$/, t);
  assert.equal(toneCssVar('category.3'), 'var(--color-category-3, var(--color-text-default))');
  assert.equal(toneOf('nope'), 'neutral');
  const map = { active: 'success', late: 'danger', odd: 'not-a-tone' };
  assert.equal(toneFor(map, 'active'), 'success');
  assert.equal(toneFor(map, 'odd'), 'neutral', 'an unknown tone in the map is neutral');
  assert.equal(toneFor(map, 'other'), 'neutral');
  for (const k of ['__proto__', 'constructor', 'toString', 'hasOwnProperty']) assert.equal(toneFor(map, k), 'neutral', k);
  assert.equal(toneFor(undefined, 'active'), 'neutral');
  assert.equal(toneFor(Object.create({ inherited: 'danger' }), 'inherited'), 'neutral', 'only the map\'s own keys');
  assert.equal(pillTone('late', { tones: map }), 'danger');
  assert.equal(toneValue('success', { 'color.status.success': '#0a0' }), '#0a0');
  assert.equal(toneValue('category.1', { 'color.text.default': '#111' }), '#111');
});

test('an email or phone link carries the address alone: no extra recipients, no pre-filled fields', () => {
  assert.equal(formatHref('email', 'sam@example.test'), 'mailto:sam@example.test');
  for (const v of ['sam@example.test?cc=x@example.test', 'sam@example.test?body=hi', 'a@b.test&subject=x', 'a=b@example.test', 'a@example.test,b@example.test', 'a%3F@example.test', 'not an address', 'javascript:alert(1)//@x.test'])
    assert.equal(formatHref('email', v), null, v);
  assert.equal(formatHref('phone', '+1 (555) 010-0'), 'tel:+15550100');
  assert.equal(formatHref('phone', '+1 555?x'), null);
  assert.equal(formatHref('text', 'sam@example.test'), null, 'only email and phone formats link');
  assert.equal(formatHref('email', 42), null);
});
