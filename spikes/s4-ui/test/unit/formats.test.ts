// The formats and tones registries (runtime/src/registry): one entry per format name, the fallback rule for unknown
// formats and values, the tenant's declared currency, and tones that are names mapped to colour tokens.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { breaksAnywhere, columnFor, columnValue, elapsedOf, FORMAT_NAMES, FORMATS, formatHref, formatOf, formatValue, labelsOf, pillTone, TONE_NAMES, TONE_TOKENS, toneCssVar, toneFor, toneOf, toneValue } from '@s4/runtime';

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
  for (const n of ['number', 'integer', 'count', 'percent', 'progress', 'hours', 'duration', 'currency', 'ratio']) assert.equal(formatValue('abc', n, 'en'), 'abc', n);
  for (const n of ['date', 'datetime', 'datetime-short', 'time', 'when', 'date-numeric', 'datetime-numeric']) assert.equal(formatValue('not a date', n, 'en'), 'not a date', n);
  assert.equal(formatValue({ a: 1 }, 'text', 'en'), '', 'an object never reads [object Object]');
  assert.equal(formatValue(5, 'integer', 'not a locale!'), '5', 'a locale Intl refuses falls back to plain text');
});

test('the existing formats keep their output', () => {
  assert.equal(formatValue(1.25, 'hours', 'en'), '1.3 h');
  // French keeps a number and its unit on one line with a no-break space
  for (const [n, en, fr] of [[12.5, '12 hr 30 min', '12 h 30 min'], [2, '2 hr', '2 h'], [0.75, '45 min', '45 min'], [0, '0 min', '0 min'], [1.9999, '2 hr', '2 h'], [-1.5, '-1 hr 30 min', '-1 h 30 min']] as const) {
    assert.equal(formatValue(n, 'duration', 'en'), en, `HOURS AND MINUTES of ${n}`);
    assert.equal(formatValue(n, 'duration', 'fr').replace(/\s/g, ' '), fr, `HOURS AND MINUTES of ${n}`);
  }
  assert.equal(formatValue('12.5', 'duration', 'en'), '12 hr 30 min', 'a decimal sent as text');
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
  for (const t of TONE_NAMES) assert.match(toneCssVar(t), /^var\(--[a-z0-9-]+\)$/, t);
  assert.equal(toneCssVar('category.3'), 'var(--color-category-3)');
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
  assert.equal(toneValue('category.1', { 'color.category.1': '#111' }), '#111');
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

test('labels (G-PCA-8): a list of references reads its items\' labels, a dash for one the reader may not see', () => {
  const v = [{ id: 'a1', label: 'Maths' }, { id: 'b2', label: null }, { id: 'c3', label: 'Physics' }];
  assert.equal(formatValue(v, 'labels', 'en'), 'Maths, —, Physics');
  assert.equal(formatValue([], 'labels', 'en'), '—', 'an empty list is a dash');
  assert.equal(formatValue(['Maths', ''], 'labels', 'en'), 'Maths, —', 'bare strings are their own labels');
  assert.equal(formatValue('x', 'labels', 'en'), 'x', 'a value that is not a list is plain text');
  assert.equal(formatOf('labels')?.render, 'chips');
  assert.deepEqual(labelsOf(v), ['Maths', '—', 'Physics']);
  assert.equal(labelsOf('x'), null);
  // the plain fallback reads an item's label too, so a column without a format never prints only commas
  assert.equal(formatValue(v, undefined, 'en'), 'Maths, —, Physics');
  assert.equal(formatValue({ id: 'a1', label: 'Maths' }, 'text', 'en'), 'Maths');
});

test('date-numeric and datetime-numeric (G-PCA-12): digits in the locale\'s order, with the year, no weekday', () => {
  assert.equal(formatValue('2026-12-01', 'date-numeric', 'fr-FR'), '01/12/2026');
  assert.equal(formatValue('2026-12-01', 'date-numeric', 'en-US'), '12/01/2026');
  assert.equal(formatValue('2026-12-01', 'date-numeric', 'fr-FR', { zone: 'Pacific/Kiritimati' }), '01/12/2026', 'a calendar date is that date in any zone');
  assert.equal(formatValue('2026-12-01T23:30:00Z', 'date-numeric', 'fr-FR', { zone: 'Europe/Paris' }), '02/12/2026', 'an instant: its day in the record\'s zone');
  assert.equal(formatValue('2026-12-01T09:30:00Z', 'datetime-numeric', 'fr-FR', { zone: 'Europe/Paris' }), '01/12/2026 10:30');
});

test('range (G-PCB-3): two numbers as one value with a unit; one end alone; both empty is a dash', () => {
  assert.equal(formatValue({ from: 11, to: 16, unit: 'ans' }, 'range', 'fr'), '11–16 ans');
  assert.equal(formatValue([3, 5], 'range', 'en'), '3–5');
  assert.equal(formatValue({ from: 11, to: null, unit: 'years' }, 'range', 'en'), '≥ 11 years');
  assert.equal(formatValue({ from: '', to: 16 }, 'range', 'en'), '≤ 16');
  assert.equal(formatValue({ from: 7, to: 7, unit: 'years' }, 'range', 'en'), '7 years', 'equal ends are one number');
  assert.equal(formatValue({ from: null, to: null, unit: 'years' }, 'range', 'en'), '—');
  assert.equal(formatValue('11', 'range', 'en'), '11', 'a value that is not a pair is plain text');
  assert.equal(formatValue({ from: 1000, to: 2500.5 }, 'range', 'fr'), '1\u202f000–2\u202f500,5', 'locale digits');
});

test('columnValue (G-PCB-3): a range column reads its two fields; other columns their field', () => {
  const row = { min_age: 11, max_age: 16, name: 'B1', none_a: null, none_b: '' };
  const col = { field: 'min_age', format: 'range', range: { to: 'max_age', unit: 'years' } };
  assert.deepEqual(columnValue(row, col), { from: 11, to: 16, unit: 'years' });
  assert.equal(columnValue(row, { field: 'none_a', format: 'range', range: { to: 'none_b' } }), null, 'both ends empty: no value');
  assert.equal(columnValue(row, { field: 'min_age', range: { to: 'max_age' } }), 11, 'no range format: the field alone');
  assert.equal(columnValue(row, 'name'), 'B1');
  assert.equal(columnFor('min_age', ['name', col]), col);
  assert.equal(columnFor('other', ['name', col]), 'other');
});

test('G-PCC-PW4 date_range: two dates as one span, one end alone, none a dash', () => {
  assert.equal(formatValue({ from: '2026-09-01', to: '2027-07-05' }, 'date_range', 'en'), 'Sep 1, 2026 – Jul 5, 2027', 'PW4: BOTH ENDS');
  assert.equal(formatValue(['2026-09-01', '2027-07-05'], 'date_range', 'fr'), '1 sept. 2026 – 5 juil. 2027', 'PW4: LOCALE');
  assert.equal(formatValue({ from: '2026-09-01', to: null }, 'date_range', 'en'), 'Sep 1, 2026 –');
  assert.equal(formatValue({ from: '', to: '2027-07-05' }, 'date_range', 'en'), '– Jul 5, 2027');
  assert.equal(formatValue({ from: null, to: null }, 'date_range', 'en'), '—');
  assert.equal(formatValue('2026-09-01', 'date_range', 'en'), '2026-09-01', 'a value that is not a pair is plain text');
  assert.deepEqual(columnValue({ starts_on: '2026-09-01', ends_on: '2027-07-05' }, { field: 'starts_on', format: 'date_range', range: { to: 'ends_on' } }), { from: '2026-09-01', to: '2027-07-05' }, 'PW4: THE COLUMN READS BOTH FIELDS');
});

test('G-PCC-PW4 elapsedOf: today\'s place in a span, 0 before, 1 after, null without both ends', () => {
  const span = { from: '2026-09-01', to: '2026-09-10' };
  assert.equal(elapsedOf(span, new Date('2026-08-01T00:00:00Z'), 'UTC'), 0, 'PW4: BEFORE THE START');
  assert.equal(elapsedOf(span, new Date('2026-09-06T00:00:00Z'), 'UTC'), 0.5, 'PW4: HALFWAY, THE END DAY COUNTED WHOLE');
  assert.equal(elapsedOf(span, new Date('2026-09-10T12:00:00Z'), 'UTC'), 0.95, 'PW4: ON THE LAST DAY, NOT YET DONE');
  assert.equal(elapsedOf(span, new Date('2026-12-01T00:00:00Z'), 'UTC'), 1, 'PW4: AFTER THE END');
  assert.equal(elapsedOf({ from: '2026-09-01', to: null }), null);
  assert.equal(elapsedOf({ from: '2026-09-10', to: '2026-09-01' }), null, 'an end before the start');
});

test('G-PCC-PW4 elapsedOf reads a calendar span by the wall clock of its zone (#165 NIT 1)', () => {
  const span = { from: '2026-09-01', to: '2026-09-10' };
  // 03:00 UTC on the first day is still the evening before in Los Angeles and already morning in Paris
  const at = new Date('2026-09-01T03:00:00Z');
  assert.equal(elapsedOf(span, at, 'America/Los_Angeles'), 0, 'PW4: NOT STARTED BEFORE MIDNIGHT IN ITS ZONE');
  assert.ok(elapsedOf(span, at, 'Europe/Paris')! > 0, 'PW4: STARTED AFTER MIDNIGHT IN ITS ZONE');
  assert.equal(elapsedOf(span, new Date('2026-09-06T00:00:00Z'), 'UTC'), 0.5);
  assert.equal(elapsedOf({ from: '2026-09-01T00:00:00Z', to: '2026-09-11T00:00:00Z' }, new Date('2026-09-06T00:00:00Z'), 'America/Los_Angeles'), 0.5, 'instants are not shifted');
});

test('G-PCC-PW7 breaksAnywhere: a run of 25 characters with no space, and only that (#163 NIT 2)', () => {
  assert.equal(breaksAnywhere('a'.repeat(24)), false, 'PW7: 24 CHARACTERS STAY WHOLE');
  assert.equal(breaksAnywhere('a'.repeat(25)), true, 'PW7: 25 CHARACTERS MAY BREAK');
  assert.equal(breaksAnywhere(`${'a'.repeat(15)} ${'b'.repeat(15)}`), false, 'PW7: A SPACE SPLITS THE RUN');
  assert.equal(breaksAnywhere(`https://video.example.test/watch/${'x'.repeat(10)}`), true, 'a URL');
  assert.equal(breaksAnywhere(123456789012345678901234567890), false, 'not a string');
  assert.equal(breaksAnywhere(null), false);
});

test('G-PCB-20: datetime_span shows the start\'s long date, then both wall times in the record\'s zone', () => {
  const span = { from: '2026-11-23T16:00:00Z', to: '2026-11-23T17:00:00Z' };
  const fr = formatValue(span, 'datetime_span', 'fr', { zone: 'Europe/Paris' });
  assert.equal(fr, 'lundi 23 novembre 2026, 17:00 – 18:00');
  assert.equal(formatValue(span, 'datetime_span', 'en-GB', { zone: 'Europe/London' }), 'Monday, 23 November 2026, 16:00 – 17:00', 'the zone moves the wall times');
  assert.equal(formatValue({ from: '2026-11-23T22:00:00Z', to: '2026-11-24T01:00:00Z' }, 'datetime_span', 'fr', { zone: 'Europe/Paris' }), 'lundi 23 novembre 2026, 23:00 – mardi 24 novembre 2026, 02:00', 'an end on another day shows its date');
  assert.equal(formatValue({ from: '2026-11-23T16:00:00Z', to: null }, 'datetime_span', 'fr', { zone: 'Europe/Paris' }), 'lundi 23 novembre 2026, 17:00', 'no end: the start alone');
  assert.equal(formatValue({ from: null, to: '2026-11-23T17:00:00Z' }, 'datetime_span', 'fr', { zone: 'Europe/Paris' }), '– lundi 23 novembre 2026, 18:00', 'only an end: a dash, then the end, as date_range');
  assert.equal(formatValue({ from: null, to: null }, 'datetime_span', 'fr'), '—');
  assert.equal(formatValue('soon', 'datetime_span', 'fr'), 'soon', 'not a pair: plain text');
});

test('G-PCB-20: a datetime_span column reads its field and range.to', () => {
  const col = { field: 'starts_at', format: 'datetime_span', range: { to: 'ends_at' } };
  assert.deepEqual(columnValue({ starts_at: 'a', ends_at: 'b' }, col), { from: 'a', to: 'b' });
  assert.equal(columnValue({ starts_at: 'a', ends_at: 'b' }, { field: 'starts_at', format: 'datetime' }), 'a');
});
