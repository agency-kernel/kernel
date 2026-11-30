// G19: times show as wall times in the record's zone (a session's `time_zone`), else in the reader's; never in UTC.
// A Paris session at 18:01 shows 18:01 on both sides of the DST change (27 to 28 March 2027), wherever the reader is.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { formatValue } from '@s4/runtime';

const PARIS = 'Europe/Paris';
// 18:01 in Paris: CET (UTC+1) the day before the change, CEST (UTC+2) the day after
const BEFORE = '2027-03-27T17:01:00Z';
const AFTER = '2027-03-28T16:01:00Z';

test('time, datetime-short and datetime show the record\'s wall time across a DST change', () => {
  for (const at of [BEFORE, AFTER]) {
    assert.equal(formatValue(at, 'time', 'en-GB', PARIS), '18:01', at);
    assert.match(formatValue(at, 'datetime-short', 'en-GB', PARIS), /18:01/, at);
    assert.match(formatValue(at, 'datetime', 'en-GB', PARIS), /18:01/, at);
  }
  assert.match(formatValue(BEFORE, 'datetime-short', 'en-GB', PARIS), /27 Mar/);
  // past midnight in Paris, still the evening before in UTC: the day is Paris's
  assert.match(formatValue('2027-03-27T23:30:00Z', 'date', 'en-GB', PARIS), /28 Mar/);
});

test('without a zone of its own, a time is the reader\'s wall time, not UTC', () => {
  // the reader in Tokyo (UTC+9): a fresh process, so its zone is the one the formats use
  const code = `import('@s4/runtime').then(({ formatValue }) => console.log(formatValue('${BEFORE}', 'time', 'en-GB'), formatValue('${BEFORE}', 'datetime-short', 'en-GB')))`;
  const r = spawnSync(process.execPath, ['--import', 'tsx', '-e', code], { env: { ...process.env, TZ: 'Asia/Tokyo' }, encoding: 'utf8', cwd: fileURLToPath(new URL('../..', import.meta.url)) });
  assert.equal(r.status, 0, r.stderr);
  const [time] = r.stdout.trim().split(' ');
  assert.equal(time, '02:01', 'Tokyo wall time (17:01 UTC + 9 h)');
  assert.match(r.stdout, /02:01/);
});

test('a calendar date is that date in any zone; an unknown zone is the reader\'s', () => {
  assert.match(formatValue('2027-03-28', 'date', 'en-GB', 'Pacific/Honolulu'), /28 Mar/);
  assert.match(formatValue('2027-03-28', 'date', 'en-GB', 'Pacific/Kiritimati'), /28 Mar/);
  assert.equal(formatValue(BEFORE, 'time', 'en-GB', 'Not/AZone'), formatValue(BEFORE, 'time', 'en-GB'));
});
