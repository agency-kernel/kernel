// The line of a call under way (row k-call-reconnect), without React or LiveKit so it is tested with a fake room:
// - a line lost mid-call is joined again by itself, at most `attempts` times (the tenant's `video.reconnect_attempts`),
//   each time with a new token from the join route, waiting a little longer each time; then "Try again" is offered;
//   the count is per loss: a rejoin that succeeds starts it afresh, so a line that keeps dropping and coming back is
//   joined again for as long as each rejoin succeeds (bounded by the window's close, which ends the token);
// - the token is renewed from the join route a minute before it ends, so a later rejoin never uses a spent one (and
//   again before the new one ends, as long as each new one ends later: the window's close caps them);
// - the same account joining from a second device takes the call over: this one stops, says so, joins nothing again.
// Leaving stops everything: no retry, no renewal.
import type { LiveRoom } from './logic.ts';

/** Why a connected room went away: the same person joined elsewhere (`taken_over`), or anything else (`lost`). */
export type Gone = 'taken_over' | 'lost';

/** Why LiveKit says a room went away (`RoomEvent.Disconnected`): only `DUPLICATE_IDENTITY` (the same person joined from
 * another device) is a take-over; anything else is a lost line. */
export const goneOf = (reason: unknown, duplicateIdentity: unknown): Gone => (reason !== undefined && reason === duplicateIdentity ? 'taken_over' : 'lost');

/** One connection to a room. `onGone` is called at most once, only after `connect` resolved. */
// `hangUp`, not `close`: a pack command name may not be a literal in renderer code (H1).
export type Connection = { onGone(fn: (why: Gone) => void): void; hangUp(): void };
export type Connect = (room: LiveRoom) => Promise<Connection>;

export type Line =
  | { state: 'joining' }
  | { state: 'joined' }
  | { state: 'reconnecting'; attempt: number; of: number }
  // `error`: the provider's, from the join that failed or the last rejoin tried (k-client-diagnostics reports it)
  | { state: 'failed'; error?: unknown }
  | { state: 'dropped'; error?: unknown }
  | { state: 'taken_over' };

export type Timers = { set(fn: () => void, ms: number): unknown; clear(id: unknown): void; now(): number };
const realTimers: Timers = { set: (fn, ms) => setTimeout(fn, ms), clear: (id) => clearTimeout(id as any), now: () => Date.now() };

/** The wait before attempt `n` (1-based): 1 s, 2 s, 4 s, then 8 s each. */
export const backoff = (n: number) => 1000 * 2 ** Math.min(n - 1, 3);
/** How long before the token's end it is renewed. */
export const RENEW_BEFORE_MS = 60_000;

export type LineControl = {
  /** Joins (again, after `failed`, `dropped` or `taken_over`: the person asked, so the count starts afresh). */
  join(): void;
  /** The person left: closes the connection, no retry, no renewal. */
  leave(): void;
  /** The connection now in use (to mute, share...), or null. */
  current(): Connection | null;
};

export function createLine(opts: {
  room: LiveRoom;
  connect: Connect;
  /** Asks the join route again: a new room (a new token), or null when it gives none (the window closed...). */
  renew: () => Promise<LiveRoom | null>;
  onLine: (l: Line) => void;
  /** Called with each new connection (to show its cameras); the old one is closed first. */
  onConnection?: (c: Connection) => void;
  timers?: Timers;
}): LineControl {
  const t = opts.timers ?? realTimers;
  let room = opts.room;
  let conn: Connection | null = null;
  let stopped = false;
  // each join or rejoin gets a number: an answer that arrives after a newer one began (or after leaving) is dropped
  let round = 0;
  let wait: unknown = null;
  let renewal: unknown = null;
  const tell = (l: Line) => !stopped && opts.onLine(l);

  const scheduleRenewal = () => {
    if (renewal !== null) t.clear(renewal);
    renewal = null;
    if (room.expiresAt === undefined) return;
    renewal = t.set(() => {
      renewal = null;
      void opts.renew().then(
        (next) => {
          if (stopped || !next) return;
          const later = next.expiresAt !== undefined && room.expiresAt !== undefined && next.expiresAt > room.expiresAt;
          room = next;
          // a token that ends no later (the window's close caps it) is the last one: no other renewal is planned
          if (later) scheduleRenewal();
        },
        () => undefined,
      );
    }, Math.max(0, room.expiresAt - RENEW_BEFORE_MS - t.now()));
  };

  const close = () => {
    const c = conn;
    conn = null;
    c?.hangUp();
  };

  const attach = (c: Connection, mine: number) => {
    conn = c;
    opts.onConnection?.(c);
    c.onGone((why) => {
      if (stopped || mine !== round || conn !== c) return;
      conn = null;
      if (why === 'taken_over') {
        if (renewal !== null) t.clear(renewal);
        renewal = null;
        return tell({ state: 'taken_over' });
      }
      rejoin(1);
    });
  };

  const rejoin = (attempt: number, error?: unknown) => {
    const of = room.attempts;
    if (attempt > of) return tell({ state: 'dropped', error });
    const mine = ++round;
    tell({ state: 'reconnecting', attempt, of });
    wait = t.set(async () => {
      wait = null;
      // a new token for each attempt: the old one may have ended while the line was down
      const next = await opts.renew().catch(() => null);
      if (stopped || mine !== round) return;
      if (next) room = next;
      try {
        const c = await opts.connect(room);
        if (stopped || mine !== round) return c.hangUp();
        attach(c, mine);
        scheduleRenewal();
        tell({ state: 'joined' });
      } catch (e) {
        if (!stopped && mine === round) rejoin(attempt + 1, e);
      }
    }, backoff(attempt));
  };

  return {
    join() {
      if (stopped) return;
      if (wait !== null) t.clear(wait);
      wait = null;
      close();
      const mine = ++round;
      tell({ state: 'joining' });
      opts.connect(room).then(
        (c) => {
          if (stopped || mine !== round) return c.hangUp();
          attach(c, mine);
          scheduleRenewal();
          tell({ state: 'joined' });
        },
        (error) => !stopped && mine === round && tell({ state: 'failed', error }),
      );
    },
    leave() {
      stopped = true;
      round++;
      if (wait !== null) t.clear(wait);
      if (renewal !== null) t.clear(renewal);
      wait = renewal = null;
      close();
    },
    current: () => conn,
  };
}
