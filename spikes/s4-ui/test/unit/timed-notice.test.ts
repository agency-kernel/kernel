// notice@2 (fx-scr-banner): a banner bound to a field and a time of one record.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, walkDoc } from '@s4/compiler';
import { createRecordsApi, leftText, timedNotice } from '@s4/runtime';
import { BLOCK_PROPS } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const at = (hm: string) => Date.parse(`2027-01-25T${hm}Z`);
const row = { id: 'o1', title: 'Maths', status: 'scheduled', starts_at: '2027-01-25T10:00:00Z', ends_at: '2027-01-25T11:00:00Z' };
const say = (p: object, now: number, r: object | undefined = row) => timedNotice({ label: 'Soon', ...p } as any, r as any, now, 'en', (_, v) => String(v));

test('it shows between its two times, whole minutes to the second, and says when to look again', () => {
  const p = { from: { field: 'starts_at', minutes: -15 }, until: { field: 'ends_at' } };
  assert.deepEqual(say(p, at('09:44:59')), { text: null, next: at('09:45:00') }, 'THE BANNER SHOWS BEFORE ITS TIME');
  assert.deepEqual(say(p, at('09:45:00')), { text: 'Soon', next: at('11:00:00') });
  assert.deepEqual(say(p, at('11:00:00')), { text: null, next: null }, 'THE BANNER STAYS AFTER ITS TIME');
  assert.equal(say(p, at('10:00:00'), { ...row, ends_at: null }).text, null, 'a time that is empty is no condition met');
});

test('every condition holds or nothing is drawn; what the reader may not see draws nothing', () => {
  const p = { when: { field: 'status', is: ['cancelled'] }, from: { field: 'starts_at' } };
  assert.equal(say(p, at('10:30:00')).text, null, 'THE BANNER SHOWS THOUGH THE FIELD SAYS OTHERWISE');
  assert.equal(say(p, at('10:30:00'), { ...row, status: 'cancelled' }).text, 'Soon');
  assert.equal(say(p, at('09:30:00'), { ...row, status: 'cancelled' }).text, null);
  assert.equal(say(p, at('10:30:00'), undefined).text, null, 'no record, no banner');
  assert.equal(say({ ...p, label: 'With {tutor}' }, at('10:30:00'), { ...row, status: 'cancelled' }).text, null, 'A SENTENCE IS SHOWN WITH A HOLE');
});

test('{left} counts whole minutes to the end and changes at the minute', () => {
  const p = { label: '{title} opens in {left}', until: { field: 'starts_at' } };
  assert.deepEqual(say(p, at('09:47:30')), { text: 'Maths opens in 13 minutes', next: at('09:48:00') });
  assert.deepEqual(say(p, at('09:59:59')), { text: 'Maths opens in 1 minute', next: at('10:00:00') });
  assert.deepEqual([65, 60, 1440, 2880, 4000].map((m) => leftText(m * 60_000, 'en')), ['1 hour 5 minutes', '1 hour', '24 hours', '2 days', '2 days']);
});

const NODE = { type: 'block', id: 'banner', block: 'notice@2', props: { query: 'q.report_section.one', args: { id: 'params.id' }, label: 'Due {due_at}', when: { field: 'status', is: ['draft'] }, until: { field: 'due_at' } } };
const withBanner = (props: object = {}, edit: (f: any) => void = () => {}) =>
  bundleFor('oakridge-tutoring', (f: any) => {
    const n: any = structuredClone(NODE);
    Object.assign(n.props, props);
    f.pages['page.report'].layout.children.push(n);
    edit(f);
  });

test('the compiler refuses a banner that could not work', () => {
  const codes = (props: object) => withBanner(props).errors.map((e: any) => e.code);
  assert.deepEqual(codes({}), []);
  assert.ok(codes({ when: undefined, until: undefined }).includes('ui.notice.no_condition'), 'A BANNER WITHOUT A CONDITION IS TAKEN');
  assert.ok(codes({ query: 'q.report_sections.list', args: {} }).includes('ui.notice.not_one_record'), 'A BANNER OVER A LIST IS TAKEN');
  assert.ok(codes({ until: { field: 'summary' } }).includes('ui.notice.not_a_time'), 'A BANNER UNTIL A TEXT IS TAKEN');
  assert.ok(codes({ when: { field: 'status', is: ['nope'] } }).includes('ui.notice.value_not_option'), 'A BANNER FOR A VALUE NO RECORD HAS IS TAKEN');
  assert.ok(codes({ label: 'In {left}', until: undefined }).includes('ui.notice.left_without_until'), 'A COUNTDOWN TO NOTHING IS TAKEN');
  for (const props of [{ label: 'For {nope}' }, { until: { field: 'nope' } }, { when: { field: 'nope', is: ['x'] } }, { formats: { nope: 'date' } }]) assert.ok(codes(props).includes('ui.ref.unknown_field'), JSON.stringify(props));
  assert.equal(BLOCK_PROPS['notice@2'].safeParse({ ...NODE.props, colour: 'red' }).success, false);
});

test('it is sent to who may read its record, and an older app shows nothing in its place', () => {
  const sent = (client: string, edit?: (f: any) => void) => {
    const { bundle } = withBanner({}, edit);
    const doc: any = compileScreen(bundle, { roles: ['coordinator'], size: 'large', client: core.clients.find((c) => c.id === client)!, locale: 'en', route: 'page.report' }).doc;
    let block: string | null = null;
    if (doc.root) walkDoc(doc.root, (n: any) => void (n.id === 'banner' && (block = n.block)));
    return block;
  };
  assert.equal(sent('web-1'), 'notice@2');
  assert.equal(sent('native-1.4'), 'notice@2');
  assert.equal(sent('native-1.0'), null, 'AN OLDER APP SHOWS SOMETHING IN PLACE OF A BANNER');
  assert.equal(sent('web-1', (f) => (f.cedar.roles.coordinator.queries = f.cedar.roles.coordinator.queries.filter((q: string) => q !== 'q.report_section.one'))), null, 'A BANNER IS SENT WITHOUT THE RIGHT TO ITS RECORD');
});

test('the time is the newest answer\'s: a kept copy does not hold it back', async () => {
  const real = globalThis.fetch;
  const dates = [3_600_000, 600_000, undefined].map((ahead) => (ahead === undefined ? undefined : new Date(Date.now() + ahead).toUTCString()));
  globalThis.fetch = (async () => {
    const date = dates.shift();
    return new Response('{}', { headers: { 'content-type': 'application/json', ...(date ? { date } : {}) } });
  }) as typeof fetch;
  try {
    const api = createRecordsApi({ tenant: 't', commands: [], queries: {} }, ['manager'], 'http://api.test', 't') as any;
    const minutes = () => Math.round((api.now() - Date.now()) / 60_000);
    const seen: number[] = [];
    for (let i = 0; i < 3; i++) {
      await api.meta(`learner${i}`).catch(() => null);
      seen.push(minutes());
    }
    assert.deepEqual(seen, [60, 60, 60], 'A KEPT ANSWER HOLDS THE CLOCK BACK');
  } finally {
    globalThis.fetch = real;
  }
});
