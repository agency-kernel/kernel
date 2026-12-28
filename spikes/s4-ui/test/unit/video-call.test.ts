// video-call@1 (f-video-call): the call page's steps (a finished device test before joining, the report prompt only
// after hanging up), what a device error means, the microphone level, which room link may be opened; the schema
// refuses loose hosts; the compiler sends the block only to whom may make the join call, drops a report prompt they
// may not open, and the build refuses hosts the tenant does not list.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, type ScreenDoc } from '@s4/schema';
import { deviceResult, handsOf, isWatcher, levelOf, liveRoom, newerHands, roomLink, START, step, watchAnswer, type CallEvent } from '../../web/src/blocks/video-call/logic.ts';
import { addCallPage, CALL_NODE, CALL_PAGE_ID, JOIN_CALL } from '../video-call.ts';
import { bundleFor, core } from './helpers.ts';

const H = ['video.example.test', '127.0.0.1'];
const run = (...es: CallEvent[]) => es.reduce(step, START);

test('joining needs a finished test; a failed one only warns; the report prompt comes only after hanging up', () => {
  assert.equal(run({ kind: 'join' }).phase, 'check', 'joined before the test finished');
  assert.equal(run({ kind: 'hang_up' }).phase, 'check');
  const ready = run({ kind: 'tested', camera: 'denied', microphone: 'ok' });
  assert.deepEqual(ready, {
    phase: 'ready',
    camera: 'denied',
    microphone: 'ok',
    heard: false,
    round: 0,
  });
  assert.equal(step(ready, { kind: 'hang_up' }).phase, 'ready', 'hung up without a call');
  const inCall = step(ready, { kind: 'join' });
  assert.equal(inCall.phase, 'in_call');
  assert.equal(step(inCall, { kind: 'retest' }).phase, 'in_call', 'a test in a call would take the devices from the room');
  const after = step(inCall, { kind: 'hang_up' });
  assert.equal(after.phase, 'after');
  assert.equal(step(after, { kind: 'rejoin' }).phase, 'in_call');
  assert.deepEqual(step(ready, { kind: 'retest' }), { ...START, round: 1 }, 'a retest is a new round, from the start');
  assert.equal(run({ kind: 'heard' }, { kind: 'tested', camera: 'ok', microphone: 'ok' }).heard, true);
  assert.equal(step(inCall, { kind: 'heard' }), inCall);
});

test('device errors by their DOMException name', () => {
  const e = (name: string) => Object.assign(new Error(name), { name });
  assert.equal(deviceResult(e('NotAllowedError')), 'denied');
  assert.equal(deviceResult(e('SecurityError')), 'denied');
  assert.equal(deviceResult(e('NotFoundError')), 'no_device');
  assert.equal(deviceResult(e('OverconstrainedError')), 'no_device');
  assert.equal(deviceResult(e('NotReadableError')), 'busy');
  assert.equal(deviceResult(e('TypeError')), 'failed');
  assert.equal(deviceResult('boom'), 'failed');
  assert.equal(deviceResult(null), 'failed');
});

test('the microphone level: silence is 0, a full swing is 1', () => {
  assert.equal(levelOf(new Uint8Array(64).fill(128)), 0);
  assert.equal(levelOf([]), 0);
  assert.equal(levelOf(Uint8Array.from({ length: 64 }, (_, i) => (i % 2 ? 0 : 255))) > 0.99, true);
  const quiet = levelOf(Uint8Array.from({ length: 64 }, (_, i) => (i % 2 ? 126 : 130)));
  assert.ok(quiet > 0 && quiet < 0.04, `${quiet}`);
});

test('a room link opens only from an answer, on a listed host, https (http to loopback only)', () => {
  assert.equal(roomLink(true, { join_url: 'https://video.example.test/t/room-1' }, 'join_url', H), 'https://video.example.test/t/room-1');
  assert.equal(roomLink(true, { join_url: 'http://127.0.0.1:8090/join/room-1' }, 'join_url', H), 'http://127.0.0.1:8090/join/room-1');
  assert.equal(roomLink(false, { join_url: 'https://video.example.test/r' }, 'join_url', H), null, 'a refusal opens nothing');
  for (const bad of [
    'https://evil.example.test/r',
    'http://video.example.test/r',
    'https://video.example.test@evil.example.test/r',
    'javascript:alert(1)',
    '/relative',
    42,
  ])
    assert.equal(roomLink(true, { join_url: bad }, 'join_url', H), null, String(bad));
  assert.equal(roomLink(true, { other: 'https://video.example.test/r' }, 'join_url', H), null);
  assert.equal(roomLink(true, null, 'join_url', H), null);
});

test('a LiveKit room is joined only from an answer, on a listed host, wss (ws to loopback only), with a token', () => {
  const LK = ['lk.example.test', '127.0.0.1'];
  const ans = (room: unknown) => ({ room, closes_at: '2026-12-22T10:00:00Z' });
  // the animator's answer offers the screen; anything but a true is no screen
  assert.equal(liveRoom(true, ans({ service: 'livekit', url: 'wss://lk.example.test', token: 't', screen_share: true }), LK)?.screenShare, true);
  for (const v of [false, 'true', 1, null])
    assert.equal(liveRoom(true, ans({ service: 'livekit', url: 'wss://lk.example.test', token: 't', screen_share: v }), LK)?.screenShare, false, 'SCREEN SHARE OFFERED WITHOUT THE ANIMATOR\'S ANSWER');
  assert.deepEqual(liveRoom(true, ans({ service: 'livekit', url: 'wss://lk.example.test', token: 't' }), LK), { url: 'wss://lk.example.test', token: 't', screenShare: false, watcher: false, shown: false, attempts: 0, controls: [], backgrounds: [], hands: { hands: [], version: 0 }, rating: false, assistant: false });
  assert.deepEqual(liveRoom(true, ans({ service: 'livekit', url: 'ws://127.0.0.1:7880', token: 't' }), LK), { url: 'ws://127.0.0.1:7880', token: 't', screenShare: false, watcher: false, shown: false, attempts: 0, controls: [], backgrounds: [], hands: { hands: [], version: 0 }, rating: false, assistant: false });
  // row k-call-reconnect: the attempts and the token's end, as the answer says, the attempts held to 0..10
  const rc = (reconnect: unknown, expires_at?: unknown) =>
    liveRoom(true, ans({ service: 'livekit', url: 'wss://lk.example.test', token: 't', reconnect, expires_at }), LK);
  assert.equal(rc({ attempts: 3 })?.attempts, 3);
  assert.equal(rc({ attempts: 50 })?.attempts, 10, 'MORE ATTEMPTS THAN THE REGISTRY ALLOWS');
  for (const a of [-1, 2.5, '3', null, undefined]) assert.equal(rc({ attempts: a })?.attempts, 0, JSON.stringify(a));
  assert.equal(rc(undefined)?.attempts, 0);
  assert.equal(rc({ attempts: 1 }, '2026-12-22T10:00:00Z')?.expiresAt, Date.parse('2026-12-22T10:00:00Z'));
  assert.equal(rc({ attempts: 1 }, 'soon')?.expiresAt, undefined);
  assert.equal(liveRoom(false, ans({ service: 'livekit', url: 'wss://lk.example.test', token: 't' }), LK), null, 'a refusal joins nothing');
  const lk = (url: string) => liveRoom(true, ans({ service: 'livekit', url, token: 't' }), LK);
  assert.equal(lk('wss://other.example.test'), null, 'LIVE ROOM ON AN UNLISTED HOST');
  assert.equal(lk('ws://lk.example.test'), null, 'LIVE ROOM OVER PLAIN WS');
  for (const room of [
    { service: 'livekit', url: 'wss://other.example.test', token: 't' },
    { service: 'livekit', url: 'ws://lk.example.test', token: 't' },
    { service: 'livekit', url: 'https://lk.example.test', token: 't' },
    { service: 'livekit', url: 'wss://u:p@lk.example.test', token: 't' },
    { service: 'livekit', url: 'wss://lk.example.test/rtc', token: 't' },
    { service: 'livekit', url: 'wss://lk.example.test/?x=1', token: 't' },
    { service: 'livekit', url: 'wss://lk.example.test', token: '' },
    { service: 'livekit', url: 'wss://lk.example.test' },
    { service: 'other', url: 'wss://lk.example.test', token: 't' },
    { service: 'livekit', url: 'not a url', token: 't' },
    'wss://lk.example.test',
    null,
  ])
    assert.equal(liveRoom(true, ans(room), LK), null, JSON.stringify(room));
  assert.equal(liveRoom(true, { join_url: 'https://lk.example.test/r' }, LK), null, 'a room link is not a LiveKit room');
});

test('schema: exact hosts (loopback only by name), a join call with its field', () => {
  const s = BLOCK_PROPS['video-call@1'];
  assert.ok(s.safeParse(CALL_NODE.props).success);
  for (const host of [
    '*.example.test',
    'Video.example.test',
    'video.example.test:443',
    'video.example.test.',
    'user@video.example.test',
    '10.0.0.1',
    'https://video.example.test',
  ])
    assert.ok(!s.safeParse({ ...CALL_NODE.props, hosts: [host] }).success, host);
  assert.ok(!s.safeParse({ ...CALL_NODE.props, hosts: [] }).success, 'no hosts: no link could ever open');
  assert.ok(!s.safeParse({ ...CALL_NODE.props, join: { call: JOIN_CALL } }).success, 'a join without its field');
  assert.ok(!s.safeParse({ ...CALL_NODE.props, after_call: { route: 'page.report' } }).success, 'a prompt without its label');
});

const T = 'oakridge-tutoring';
const compile = (b: any, roles: string[]) =>
  compileScreen(b, {
    roles,
    size: 'large',
    client: core.clients[0],
    locale: 'en',
    route: CALL_PAGE_ID,
  }).doc as ScreenDoc;
const block = (d: ScreenDoc) => {
  let out: any;
  walkDoc(d.root, (n) => n.type === 'block' && n.id === 'call' && (out = n));
  return out;
};

test('the block goes only to whom may make the join call, with the call declared', () => {
  const all = bundleFor(T, (f) => addCallPage(f));
  assert.deepEqual(all.errors, []);
  for (const role of ['tutor', 'coordinator']) {
    const d = compile(all.bundle, [role]);
    const b = block(d);
    assert.ok(b, role);
    assert.deepEqual(b.props.join, CALL_NODE.props.join);
    assert.equal(b.props.after_call.route, 'page.report');
    assert.deepEqual(d.calls?.[JOIN_CALL], {
      method: 'GET',
      path: '/v1/occurrences/{id}/join',
      input: [],
      at: {},
      preview: false,
    });
  }
  const noCall = bundleFor(T, (f) => (addCallPage(f), (f.cedar.roles.tutor.calls = ['occurrences.edit']))).bundle;
  const d = compile(noCall, ['tutor']);
  assert.equal(block(d), undefined, 'a role that may not join gets the call page block');
  assert.equal(d.calls?.[JOIN_CALL], undefined);
});

test('a report page the role may not open drops the prompt, not the call', () => {
  const noReport = bundleFor(T, (f) => {
    addCallPage(f);
    f.cedar.roles.tutor.queries = f.cedar.roles.tutor.queries.filter((q: string) => !q.startsWith('q.report_s'));
    f.cedar.roles.tutor.commands = f.cedar.roles.tutor.commands.filter((c: string) => !c.startsWith('report_s'));
  }).bundle;
  const b = block(compile(noReport, ['tutor']));
  assert.ok(b, 'the call page went with the report page');
  assert.equal(b.props.after_call, undefined);
});

test('a host the tenant does not list is refused at build', () => {
  const { errors } = bundleFor(T, (f) => {
    addCallPage(f);
    f.pages[CALL_PAGE_ID].layout.children[0].props.hosts = ['video.example.test', 'other.example.test'];
  });
  assert.ok(
    errors.some((e) => e.code === 'ui.link.not_allowed' && e.params.href === 'other.example.test'),
    JSON.stringify(errors),
  );
});

test('the join answer names the call controls this person gets, and only known ones; a hands message is the whole list', () => {
  const LK = ['lk.example.test'];
  const ans = (room: unknown) => ({ room, closes_at: '2026-12-22T10:00:00Z' });
  const r = liveRoom(
    true,
    ans({ service: 'livekit', url: 'wss://lk.example.test', token: 't', controls: ['raise_hand', 'devices', 'nosuch', 3, 'devices'], backgrounds: ['sea', 4], hands: ['p1', null], hands_version: 7 }),
    LK,
  );
  assert.deepEqual(r?.controls, ['raise_hand', 'devices'], 'A CONTROL THE ANSWER DID NOT GIVE IS SHOWN');
  assert.deepEqual(r?.backgrounds, ['sea']);
  assert.deepEqual(r?.hands, { hands: ['p1'], version: 7 });
  assert.deepEqual(liveRoom(true, ans({ service: 'livekit', url: 'wss://lk.example.test', token: 't', controls: 'raise_hand' }), LK)?.controls, [], 'A CONTROL GIVEN BY A STRING IS SHOWN');
  assert.deepEqual(handsOf(JSON.stringify({ t: 'hands', hands: ['a', 'b'], version: 9 })), { hands: ['a', 'b'], version: 9 });
  assert.deepEqual(handsOf(JSON.stringify({ t: 'hands', hands: ['a'] })), { hands: ['a'], version: 0 });
  assert.equal(handsOf(JSON.stringify({ t: 'stroke', hands: ['a'] })), null, 'A BOARD MESSAGE IS TAKEN FOR HANDS');
  assert.equal(handsOf('not json'), null);
});

test('a list of hands older than the one shown is dropped (review rev8 #114: two answers out of order)', () => {
  const shown = { hands: ['pupil', 'tutor'], version: 9 };
  assert.equal(newerHands(shown, { hands: ['pupil'], version: 8 }), shown, 'A LATE LIST OF HANDS REPLACES A NEWER ONE');
  assert.deepEqual(newerHands(shown, { hands: ['tutor'], version: 10 }), { hands: ['tutor'], version: 10 });
  // the same version again (an answer and its own message): taken, it is the same list
  assert.deepEqual(newerHands(shown, { hands: ['pupil', 'tutor'], version: 9 }), shown);
});

test('watching (row k-call-guests): only a watcher’s room is watched, with nothing to publish or control', () => {
  const LK = ['lk.example.test'];
  const ans = (room: unknown) => ({ room, closes_at: '2026-12-22T10:00:00Z' });
  const room = { service: 'livekit', url: 'wss://lk.example.test', token: 't', watcher: true, shown: true, screen_share: true, controls: ['raise_hand'] };
  const w = watchAnswer(true, ans(room), LK);
  assert.ok(w && 'live' in w, 'A WATCHER’S ROOM IS NOT WATCHED');
  assert.equal(w.live.watcher, true);
  assert.equal(w.live.shown, true);
  assert.equal(w.live.screenShare, false, 'A WATCHER GETS THE SCREEN SHARE');
  assert.deepEqual(w.live.controls, [], 'A WATCHER GETS CONTROLS');
  const hidden = watchAnswer(true, ans({ ...room, shown: false }), LK);
  assert.equal(hidden && 'live' in hidden && hidden.live.shown, false);
  // a participant's room from the watch route is not watched: the page would turn on the devices
  assert.equal(watchAnswer(true, ans({ ...room, watcher: undefined }), LK), null, 'A PARTICIPANT’S ROOM IS WATCHED');
  assert.equal(watchAnswer(true, ans({ ...room, url: 'wss://elsewhere.example.test' }), LK), null);
  assert.equal(watchAnswer(false, ans(room), LK), null);
  assert.deepEqual(watchAnswer(true, { opens_at: '2026-12-01T13:50:00Z' }, LK), { opensAt: Date.parse('2026-12-01T13:50:00Z') });
  assert.equal(watchAnswer(true, { opens_at: 'soon' }, LK), null);
  // a join answer's room is no watcher's, whatever `shown` says
  assert.equal(liveRoom(true, ans({ ...room, watcher: 'yes' }), LK)?.watcher, false);
  assert.equal(liveRoom(true, ans({ service: 'livekit', url: 'wss://lk.example.test', token: 't', shown: true }), LK)?.shown, false);
  // watching starts from the test, ready or after, without devices; never twice
  assert.equal(run({ kind: 'watch' }).phase, 'in_call');
  const after = run({ kind: 'watch' }, { kind: 'hang_up' });
  assert.equal(after.phase, 'after');
  assert.equal(step(after, { kind: 'watch' }).phase, 'in_call');
  assert.equal(isWatcher({ identity: 'w', attributes: { role: 'watcher' } }), true);
  for (const p of [{ identity: 'p' }, { attributes: {} }, { attributes: { role: 'pupil' } }, null, 'watcher'])
    assert.equal(isWatcher(p), false, JSON.stringify(p));
});

test('the watch route goes only to the roles that may make it; it never replaces the join', () => {
  const all = bundleFor(T, (f) => addCallPage(f));
  for (const role of ['tutor', 'coordinator']) {
    const d = compile(all.bundle, [role]);
    assert.deepEqual(block(d).props.watch, CALL_NODE.props.watch);
    assert.equal(d.calls?.['occurrences.watch']?.path, '/v1/occurrences/{id}/watch', role);
  }
  const noWatch = bundleFor(T, (f) => (addCallPage(f), (f.cedar.roles.coordinator.calls = f.cedar.roles.coordinator.calls!.filter((c: string) => c !== 'occurrences.watch')))).bundle;
  const d = compile(noWatch, ['coordinator']);
  assert.ok(block(d), 'the call page stays without the watch route');
  assert.equal(d.calls?.['occurrences.watch'], undefined, 'A ROLE THAT MAY NOT WATCH GETS THE WATCH ROUTE');
});

test('rating (row k-call-rating): asked only when the join answer says so, never of a watcher', () => {
  const LK = ['lk.example.test'];
  const ans = (room: unknown) => ({ room, closes_at: '2026-12-22T10:00:00Z' });
  const room = { service: 'livekit', url: 'wss://lk.example.test', token: 't' };
  assert.equal(liveRoom(true, ans({ ...room, rating: true }), LK)?.rating, true, 'A PERSON TO ASK IS NOT ASKED');
  for (const r of [undefined, false, 'yes', 1]) assert.equal(liveRoom(true, ans({ ...room, rating: r }), LK)?.rating, false, `ASKED ON rating: ${r}`);
  assert.equal(liveRoom(true, ans({ ...room, rating: true, watcher: true }), LK)?.rating, false, 'A WATCHER IS ASKED TO RATE');
  const w = watchAnswer(true, ans({ ...room, watcher: true, rating: true }), LK);
  assert.ok(w && 'live' in w);
  assert.equal(w.live.rating, false, 'A WATCHER IS ASKED TO RATE');
});

test('assistant (f-ai-assistant): offered only when the join answer says so, never to a watcher', () => {
  const LK = ['lk.example.test'];
  const ans = (room: unknown) => ({ room, closes_at: '2026-12-22T10:00:00Z' });
  const room = { service: 'livekit', url: 'wss://lk.example.test', token: 't' };
  assert.equal(liveRoom(true, ans({ ...room, assistant: true }), LK)?.assistant, true, 'THE ASSISTANT NOT OFFERED WHEN THE JOIN ANSWER OFFERS IT');
  for (const a of [undefined, false, 'yes', 1]) assert.equal(liveRoom(true, ans({ ...room, assistant: a }), LK)?.assistant, false, `THE ASSISTANT OFFERED ON assistant: ${a}`);
  assert.equal(liveRoom(true, ans({ ...room, assistant: true, watcher: true }), LK)?.assistant, false, 'A WATCHER IS OFFERED THE ASSISTANT');
});
