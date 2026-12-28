// Row k-call-reconnect: the line of a call under way, on a fake room and fake timers. Each case of the row: a lost
// line joined again by itself (with a new token), the attempts used up, the token renewed before it ends, a second
// device taking over, leaving stopping everything.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { DisconnectReason } from 'livekit-client';
import { backoff, createLine, goneOf, RENEW_BEFORE_MS, type Connection, type Gone, type Timers } from '../../web/src/blocks/video-call/reconnect.ts';
import type { LiveRoom } from '../../web/src/blocks/video-call/logic.ts';

/** Fake timers: `run(ms)` moves the clock and runs what is due, letting the promises settle between. */
function fakeTimers() {
  let now = 0;
  let next = 1;
  const due = new Map<number, { at: number; fn: () => void }>();
  const timers: Timers = {
    set: (fn, ms) => (due.set(next, { at: now + ms, fn }), next++),
    clear: (id) => void due.delete(id as number),
    now: () => now,
  };
  const settle = async () => {
    for (let i = 0; i < 20; i++) await Promise.resolve();
  };
  const run = async (ms: number) => {
    const end = now + ms;
    for (;;) {
      await settle();
      const first = [...due.entries()].sort((a, b) => a[1].at - b[1].at)[0];
      if (!first || first[1].at > end) break;
      due.delete(first[0]);
      now = first[1].at;
      first[1].fn();
    }
    now = end;
    await settle();
  };
  return { timers, run, pending: () => due.size };
}

/** A fake room: `connect` answers as `answers` says (true joins, false refuses), each connection can be cut. */
function fakeRoom(answers: boolean[] = []) {
  const tokens: string[] = [];
  const conns: { c: Connection; gone: (why: Gone) => void; closed: boolean }[] = [];
  const connect = async (room: LiveRoom) => {
    tokens.push(room.token);
    if (answers.length && !answers.shift()) throw new Error(`refused ${tokens.length}`);
    let fn: (why: Gone) => void = () => undefined;
    const e = { c: { onGone: (f: (why: Gone) => void) => void (fn = f), hangUp: () => void (e.closed = true) }, gone: (w: Gone) => fn(w), closed: false };
    conns.push(e);
    return e.c;
  };
  return { connect, tokens, conns, last: () => conns[conns.length - 1] };
}

const ROOM: LiveRoom = { url: 'wss://lk.example.test', token: 't0', screenShare: false, watcher: false, shown: false, attempts: 3, controls: [], backgrounds: [], hands: { hands: [], version: 0 }, rating: false, assistant: false };

/** `extend`: each renewal's token ends this much later than the one before (0: the same end, the window's close). */
function line(room: LiveRoom, answers?: boolean[], renewOk = true, extend = 0) {
  const t = fakeTimers();
  const r = fakeRoom(answers);
  const lines: string[] = [];
  // the provider's error each `failed` and `dropped` carries (k-client-diagnostics reports it)
  const errors: unknown[] = [];
  let n = 0;
  let end = room.expiresAt;
  const renewals: number[] = [];
  const l = createLine({
    room,
    connect: r.connect,
    renew: async () => {
      renewals.push(t.timers.now());
      if (!renewOk) return null;
      if (end !== undefined) end += extend;
      return { ...room, token: `t${++n}`, ...(end !== undefined ? { expiresAt: end } : {}) };
    },
    onLine: (x) => (lines.push(x.state === 'reconnecting' ? `reconnecting ${x.attempt}/${x.of}` : x.state), (x.state === 'failed' || x.state === 'dropped') && errors.push(x.error)),
    timers: t.timers,
  });
  return { l, t, r, lines, renewals, errors };
}

test('a lost line is joined again by itself, with a new token, and the call goes on', async () => {
  const { l, t, r, lines } = line(ROOM);
  l.join();
  await t.run(0);
  assert.deepEqual(lines, ['joining', 'joined']);
  r.last().gone('lost');
  await t.run(backoff(1));
  assert.deepEqual(lines, ['joining', 'joined', 'reconnecting 1/3', 'joined'], 'LOST LINE NOT JOINED AGAIN');
  assert.deepEqual(r.tokens, ['t0', 't1'], 'REJOINED WITH THE OLD TOKEN');
  assert.equal(l.current(), r.last().c);
  // lost again later: the count starts afresh (it was joined in between)
  r.last().gone('lost');
  await t.run(backoff(1));
  assert.equal(lines[lines.length - 1], 'joined');
  assert.ok(lines.includes('reconnecting 1/3'));
});

test('the attempts are used up: the line is dropped and Try again is left to the person', async () => {
  const { l, t, r, lines, errors } = line(ROOM, [true, false, false, false, true]);
  l.join();
  await t.run(0);
  r.last().gone('lost');
  await t.run(backoff(1) + backoff(2) + backoff(3));
  assert.deepEqual(lines, ['joining', 'joined', 'reconnecting 1/3', 'reconnecting 2/3', 'reconnecting 3/3', 'dropped'], 'MORE OR FEWER ATTEMPTS THAN DECLARED');
  assert.deepEqual(errors.map((e) => (e as Error | undefined)?.message), ['refused 4'], 'THE DROPPED LINE DOES NOT CARRY THE LAST ATTEMPT\'S ERROR');
  assert.equal(r.tokens.length, 4, 'one first join, three attempts');
  await t.run(60_000);
  assert.equal(r.tokens.length, 4, 'nothing more by itself');
  // the person asks: joined again
  l.join();
  await t.run(0);
  assert.equal(lines[lines.length - 1], 'joined');
});

test('with no attempts declared the lost line is dropped at once', async () => {
  const { l, t, r, lines } = line({ ...ROOM, attempts: 0 });
  l.join();
  await t.run(0);
  r.last().gone('lost');
  await t.run(10_000);
  assert.deepEqual(lines, ['joining', 'joined', 'dropped']);
  assert.equal(r.tokens.length, 1);
});

test('the waits grow: 1 s, 2 s, 4 s, then 8 s', () => {
  assert.deepEqual([1, 2, 3, 4, 5].map(backoff), [1000, 2000, 4000, 8000, 8000]);
});

test('the token is renewed a minute before it ends, and the renewed one is used to join again', async () => {
  const { l, t, r, renewals } = line({ ...ROOM, expiresAt: 10 * 60_000 });
  l.join();
  await t.run(0);
  await t.run(10 * 60_000 - RENEW_BEFORE_MS - 1);
  assert.deepEqual(renewals, [], 'renewed too early');
  await t.run(1);
  assert.deepEqual(renewals, [10 * 60_000 - RENEW_BEFORE_MS], 'TOKEN NOT RENEWED BEFORE IT ENDS');
  // the renewed token ends no later (the window's close): no other renewal; a lost line rejoins with a newer token
  await t.run(30 * 60_000);
  assert.equal(renewals.length, 1, 'RENEWED OVER AND OVER');
  r.last().gone('lost');
  await t.run(backoff(1));
  assert.deepEqual(r.tokens, ['t0', 't2']);
});

test('a token that ends later each time is renewed before each end', async () => {
  const { l, t, renewals } = line({ ...ROOM, expiresAt: 10 * 60_000 }, undefined, true, 10 * 60_000);
  l.join();
  await t.run(30 * 60_000);
  assert.deepEqual(renewals, [9, 19, 29].map((m) => m * 60_000), 'TOKEN NOT RENEWED BEFORE EACH END');
});

test('a renewal that gets nothing keeps the call and its token', async () => {
  const { l, t, r, lines, renewals } = line({ ...ROOM, expiresAt: 2 * 60_000 }, undefined, false);
  l.join();
  await t.run(2 * 60_000);
  assert.equal(renewals.length, 1);
  assert.deepEqual(lines, ['joining', 'joined'], 'a renewal never cuts the call');
  r.last().gone('lost');
  await t.run(backoff(1));
  assert.deepEqual(r.tokens, ['t0', 't0'], 'with nothing new, the token it has');
});

test('the same account on a second device takes the call over: this one stops and joins nothing again', async () => {
  const { l, t, r, lines, renewals } = line({ ...ROOM, expiresAt: 5 * 60_000 });
  l.join();
  await t.run(0);
  r.last().gone('taken_over');
  await t.run(60 * 60_000);
  assert.deepEqual(lines, ['joining', 'joined', 'taken_over'], 'TAKEN-OVER CALL JOINED AGAIN BY ITSELF');
  assert.equal(r.tokens.length, 1);
  assert.deepEqual(renewals, [], 'no renewal for a call taken over');
  assert.equal(l.current(), null);
  // the person takes it back here
  l.join();
  await t.run(0);
  assert.equal(lines[lines.length - 1], 'joined');
});

test('leaving stops everything: no retry, no renewal, the connection closed', async () => {
  const { l, t, r, lines, renewals } = line({ ...ROOM, expiresAt: 5 * 60_000 });
  l.join();
  await t.run(0);
  r.last().gone('lost');
  l.leave();
  await t.run(60 * 60_000);
  assert.deepEqual(lines, ['joining', 'joined', 'reconnecting 1/3'], 'CALL JOINED AGAIN AFTER LEAVING');
  assert.equal(r.tokens.length, 1);
  assert.deepEqual(renewals, []);
  assert.equal(t.pending(), 0);
  // leaving while joined closes the connection
  const b = line(ROOM);
  b.l.join();
  await b.t.run(0);
  b.l.leave();
  assert.equal(b.r.last().closed, true);
});

test('a first join refused says so and does not retry by itself', async () => {
  const { l, t, r, lines, errors } = line(ROOM, [false]);
  l.join();
  await t.run(30_000);
  assert.deepEqual(lines, ['joining', 'failed']);
  assert.deepEqual(errors.map((e) => (e as Error | undefined)?.message), ['refused 1'], 'THE FAILED JOIN DOES NOT CARRY ITS ERROR');
  assert.equal(r.tokens.length, 1);
});

test("LiveKit's own reason tells a second device from a lost line", () => {
  assert.equal(goneOf(DisconnectReason.DUPLICATE_IDENTITY, DisconnectReason.DUPLICATE_IDENTITY), 'taken_over', 'SECOND DEVICE TAKEN FOR A LOST LINE');
  for (const r of [DisconnectReason.UNKNOWN_REASON, DisconnectReason.SIGNAL_CLOSE, DisconnectReason.SERVER_SHUTDOWN, DisconnectReason.PARTICIPANT_REMOVED, undefined])
    assert.equal(goneOf(r, DisconnectReason.DUPLICATE_IDENTITY), 'lost', String(r));
});
