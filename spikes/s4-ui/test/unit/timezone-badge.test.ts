// Both times (k-timezone-badge): a reader whose clock differs from the agency's sees their own time too, on every
// format that shows a time (a date-only one shows the agency's day alone), web and native alike (runtime/src/registry/formats.ts). Overseas readers, and the weeks when only
// one side has changed to summer time.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { formatValue } from '@s4/runtime';

const PARIS = 'Europe/Paris';
const both = (reader: string, extra = {}) => ({ agency: PARIS, reader, yourTime: '{time} your time', ...extra });
const t = (v: unknown, f: string, o: object) => formatValue(v, f, 'en-GB', o);

test('an overseas reader sees the agency time and their own', () => {
  const v = '2027-01-12T15:00:00Z'; // 16:00 in Paris, 10:00 in New York
  assert.equal(t(v, 'time', both('America/New_York')), '16:00 (10:00 your time)', 'a reader outside the agency zone sees both times');
  assert.match(t(v, 'datetime', both('America/New_York')), /16:00 \(10:00 your time\)$/);
  assert.equal(t(v, 'time', both(PARIS)), '16:00', 'a reader in the agency zone sees one time');
});

test('a reader whose day differs sees their weekday too', () => {
  // 16:00 on Tuesday in Paris is 04:00 on Wednesday in Auckland (summer there)
  assert.equal(t('2027-01-12T15:00:00Z', 'time', both('Pacific/Auckland')), '16:00 (Wed 04:00 your time)');
});

test('at the summer-time changes: the gap follows each side, and equal clocks show one time', () => {
  // the US changes on 14 March 2027, the EU on 28 March: in between, Paris and New York are 5 hours apart, not 6
  assert.equal(t('2027-03-20T15:00:00Z', 'time', both('America/New_York')), '16:00 (11:00 your time)');
  assert.equal(t('2027-04-03T15:00:00Z', 'time', both('America/New_York')), '17:00 (11:00 your time)');
  // Lagos has no summer time: the same clock as Paris in winter, an hour behind once Paris has changed
  assert.equal(t('2027-03-27T15:00:00Z', 'time', both('Africa/Lagos')), '16:00');
  assert.equal(t('2027-03-29T15:00:00Z', 'time', both('Africa/Lagos')), '17:00 (16:00 your time)');
});

test('a record with its own zone shows there; a span gains one second time, its start', () => {
  const o = both('America/New_York', { zone: 'Europe/London' });
  assert.equal(t('2027-01-12T15:00:00Z', 'time', o), '15:00 (10:00 your time)');
  const span = t({ from: '2027-01-12T15:00:00Z', to: '2027-01-12T16:00:00Z' }, 'datetime_span', both('America/New_York'));
  assert.match(span, /16:00 – 17:00 \(10:00 your time\)$/, span);
});

test('switched off (no words for the second time): the reader\'s zone alone, as before', () => {
  const o = { agency: PARIS, reader: 'America/New_York' };
  const plain = formatValue('2027-01-12T15:00:00Z', 'time', 'en-GB', {});
  assert.equal(t('2027-01-12T15:00:00Z', 'time', o), plain, 'without yourTime the agency zone is not used');
  assert.doesNotMatch(t('2027-01-12T15:00:00Z', 'time', o), /your time/);
});

test('a document gives both times only with its zone, the switch not off and the words', async () => {
  const { bothTimes } = await import('@s4/runtime');
  const strings = { 'runtime.your_time': '{time} your time' };
  assert.deepEqual(bothTimes({ settings: { time_zone: PARIS }, strings }), { agency: PARIS, yourTime: '{time} your time' });
  assert.deepEqual(bothTimes({ settings: { time_zone: PARIS, dual_time: false }, strings }), {}, 'the tenant switched both times off');
  assert.deepEqual(bothTimes({ settings: {}, strings }), {});
  assert.deepEqual(bothTimes({ settings: { time_zone: PARIS }, strings: {} }), {});
  assert.deepEqual(bothTimes(null), {});
});

test('a date-only format shows the agency\'s day alone, never a stray time (rev8 #102 1)', () => {
  const o = both('America/New_York');
  assert.equal(t('2027-01-12T15:00:00Z', 'date', o), 'Tue 12 Jan');
  assert.equal(t('2027-01-12T15:00:00Z', 'date-numeric', o), '12/01/2027');
  // 23:30Z is already the 13th in Paris: the agency's day, not the reader's
  assert.equal(t('2027-01-12T23:30:00Z', 'date', o), 'Wed 13 Jan');
});

test('when and date_range follow the agency\'s zone too (rev8 #102 2)', () => {
  const now = new Date('2027-01-12T09:00:00Z');
  const o = both('America/New_York', { now });
  assert.equal(t('2027-01-12T15:00:00Z', 'when', o), '16:00 (10:00 your time)', 'today in Paris: the time alone, and the reader\'s');
  assert.equal(t('2027-01-14T15:00:00Z', 'when', o), '14 Jan, 16:00 (10:00 your time)');
  const range = t({ from: '2027-01-12T23:30:00Z', to: '2027-01-14T10:00:00Z' }, 'date_range', o);
  assert.match(range, /^13/, `the range starts on the agency's day: ${range}`);
});

test('web and both native format options carry both times from the document (rev8 #102 3)', async () => {
  const doc = { kind: 'screen', settings: { time_zone: PARIS }, strings: { 'runtime.your_time': '{time} your time' } };
  const want = { agency: PARIS, yourTime: '{time} your time' };
  const pick = (o: any) => ({ agency: o.agency, yourTime: o.yourTime });
  const web = await import('../../web/src/formats.tsx');
  assert.deepEqual(pick(web.formatOptions({ doc } as any)), want, 'web formatOptions');
  await import('./native-render.ts'); // react-native resolves to react-native-web, as in the native block tests
  const nativeReg = await import('../../native/src/registry.tsx');
  assert.deepEqual(pick(nativeReg.fmtOpts({ doc } as any)), want, 'native fmtOpts');
  const logic = await import('../../native/src/blocks/records/logic.ts');
  assert.deepEqual(pick(logic.formatOptions(doc)), want, 'native records formatOptions');
});
