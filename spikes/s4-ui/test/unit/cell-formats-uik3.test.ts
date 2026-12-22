// G-UIK-3: the counter and avatar formats (text for native, CSV and screen readers; the parts the web draws).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { avatarOf, columnValue, counterOf, counterTone, formatValue } from '@s4/runtime';
import { BLOCK_PROPS } from '@s4/schema';

test('G-UIK-3: a counter is count/total from the column\'s range.to; anything else stays plain text', () => {
  const col = { field: 'done', format: 'counter', range: { to: 'total' } };
  const v = columnValue({ done: 2, total: 5 }, col);
  assert.deepEqual(counterOf(v), { n: 2, of: 5 });
  assert.equal(formatValue(v, 'counter', 'en'), '2/5');
  assert.equal(formatValue([3, 3], 'counter', 'en'), '3/3');
  assert.equal(counterOf({ from: 'x', to: 5 }), null);
  assert.equal(formatValue('soon', 'counter', 'en'), 'soon');
});

test('G-UIK-3: a counter\'s tone: neutral at zero, info while under way, success once complete', () => {
  assert.equal(counterTone({ n: 0, of: 5 }), 'neutral');
  assert.equal(counterTone({ n: 2, of: 5 }), 'info');
  assert.equal(counterTone({ n: 5, of: 5 }), 'success');
  assert.equal(counterTone({ n: 0, of: 0 }), 'neutral');
});

test('G-UIK-3: an avatar shows up to two initials on a category tone the same name always gets', () => {
  assert.equal(formatValue({ first_name: 'Ana', last_name: 'Martin' }, 'avatar', 'en'), 'Ana Martin');
  const a = avatarOf('Ana Martin')!;
  assert.equal(a.initials, 'AM');
  assert.match(a.tone, /^category\.[1-8]$/);
  assert.deepEqual(avatarOf('Ana Martin'), a);
  assert.equal(avatarOf('élodie de la Tour')!.initials, 'ÉD');
  assert.equal(avatarOf('   '), null);
  assert.equal(avatarOf('—'), null);
});

test('G-UIK-3: a column\'s second line takes a format and a tone map; both stay closed', () => {
  const ok = (columns: unknown) => BLOCK_PROPS['table@2'].safeParse({ query: 'q.x', columns }).success;
  assert.ok(ok([{ field: 'status', format: 'pill', secondary: 'stage', secondary_as: { format: 'pill', tone_map: { late: 'danger' } } }]));
  assert.equal(ok([{ field: 'a', secondary_as: { format: 'pill', tone_map: { late: 5 } } }]), false);
  assert.equal(ok([{ field: 'a', secondary_as: { format: 'pill', colour: 'red' } }]), false);
  assert.equal(ok([{ field: 'a', secondary_colour: 'red' }]), false);
});
