// `video-call@1` logic, shared by the renderer and the unit tests: the call page's steps, what a device error means,
// the microphone level, and which room link may be opened. No I/O here.
import { allowedLink } from '@s4/runtime';

/** The page's steps: testing the devices, ready to join, in the call (the room open in its own window), hung up (`after`). */
export type Phase = 'check' | 'ready' | 'in_call' | 'after';
/** What a device test found: working, refused by the person or the browser, no such device, in use elsewhere. */
export type DeviceResult = 'ok' | 'denied' | 'no_device' | 'busy' | 'failed';
/** `round`: which device test this is (a retest is a new one: the page starts its devices afresh). */
export type CallState = {
  phase: Phase;
  camera: DeviceResult | null;
  microphone: DeviceResult | null;
  heard: boolean;
  round: number;
};
export type CallEvent =
  | { kind: 'tested'; camera: DeviceResult; microphone: DeviceResult }
  | { kind: 'heard' }
  | { kind: 'retest' }
  | { kind: 'join' }
  | { kind: 'watch' }
  | { kind: 'hang_up' }
  | { kind: 'rejoin' };

export const START: CallState = {
  phase: 'check',
  camera: null,
  microphone: null,
  heard: false,
  round: 0,
};

/**
 * The next state. Joining needs a finished test (a failed one only warns: the room asks the browser again, and a
 * person without a camera still joins by voice); hanging up is only possible in a call; a hung-up person may join
 * again (a dropped line) without testing again. Any other event leaves the state as it is.
 */
export function step(s: CallState, e: CallEvent): CallState {
  switch (e.kind) {
    case 'tested':
      return s.phase === 'check' ? { ...s, phase: 'ready', camera: e.camera, microphone: e.microphone } : s;
    case 'heard':
      return s.phase === 'check' || s.phase === 'ready' ? { ...s, heard: true } : s;
    case 'retest':
      return s.phase === 'ready' ? { ...START, round: s.round + 1 } : s;
    case 'join':
      return s.phase === 'ready' ? { ...s, phase: 'in_call' } : s;
    // watching needs no devices (row k-call-guests): from the test, ready, or after watching
    case 'watch':
      return s.phase === 'in_call' ? s : { ...s, phase: 'in_call' };
    case 'hang_up':
      return s.phase === 'in_call' ? { ...s, phase: 'after' } : s;
    case 'rejoin':
      return s.phase === 'after' ? { ...s, phase: 'in_call' } : s;
  }
}

/** A failed `getUserMedia` as a result the page can explain (DOMException names, per the Media Capture spec). */
export function deviceResult(err: unknown): DeviceResult {
  const name = err && typeof err === 'object' && 'name' in err ? String((err as { name: unknown }).name) : '';
  if (name === 'NotAllowedError' || name === 'SecurityError') return 'denied';
  if (name === 'NotFoundError' || name === 'OverconstrainedError') return 'no_device';
  if (name === 'NotReadableError' || name === 'AbortError') return 'busy';
  return 'failed';
}

/** The loudness of one frame of time-domain samples (bytes centred on 128, as an analyser gives them), 0..1. */
export function levelOf(samples: ArrayLike<number>): number {
  if (!samples.length) return 0;
  let sum = 0;
  for (let i = 0; i < samples.length; i++) {
    const v = (samples[i] - 128) / 128;
    sum += v * v;
  }
  return Math.min(1, Math.sqrt(sum / samples.length));
}

/** The level from which the microphone counts as heard (a voice, not the noise floor of a silent input). */
export const HEARD_LEVEL = 0.04;

/** The room link to open, or null: the join answer's `field`, passing the block's hosts (`allowedLink`: https, or
 * http to a loopback host only; no user part). A refusal, another host or a missing field opens nothing. */
export function roomLink(ok: boolean, body: unknown, field: string, hosts: readonly string[]): string | null {
  if (!ok || !body || typeof body !== 'object') return null;
  return allowedLink((body as Record<string, unknown>)[field], hosts);
}

/** A LiveKit room the page joins itself: the server to connect to, the person's own token, and whether they may share
 * their screen (the session's animator: the token's grants decide, this only shows the button). Row k-call-reconnect:
 * how many times a lost line is joined again by itself (`attempts`, 0 to 10, 0 when the answer says nothing) and
 * when the token ends (`expiresAt`, ms since the epoch; renewed before then). */
/** The call controls a join answer may give (row k-call-controls); the page shows only those it names. */
export const CONTROLS = ['raise_hand', 'people', 'noise_reduction', 'devices', 'background', 'mic_boost'] as const;
export type Control = (typeof CONTROLS)[number];

export type LiveRoom = {
  url: string;
  token: string;
  screenShare: boolean;
  attempts: number;
  expiresAt?: number;
  /** Staff watching the call (row k-call-guests): the token only subscribes, so the page turns on no camera or
   * microphone and gives no controls; `shown`: the people in the call are told. */
  watcher: boolean;
  shown: boolean;
  /** The controls this person gets, the agency's background pictures (names) and the hands raised when they joined. */
  controls: readonly Control[];
  backgrounds: readonly string[];
  hands: HandList;
  /** Whether to ask this person, after hanging up, how the call went (row k-call-rating): never a watcher. */
  rating: boolean;
  /** Whether the page offers this person the session assistant (f-ai-assistant): never a watcher. */
  assistant: boolean;
};

/** The hands raised on a call, in raising order, with the version of the server's record they were read at. */
export type HandList = { hands: readonly string[]; version: number };

/** The list to show: `next` when it is at least as new as `shown`, else `shown` (an answer or message that arrives
 * late carries an older version, and would bring back hands lowered since, or drop hands raised since). */
export function newerHands(shown: HandList, next: HandList): HandList {
  return next.version >= shown.version ? next : shown;
}

/** A list of hands with its version (`{hands, version}`, the version a whole number, 0 when absent), or null. */
export function handList(v: unknown, list: unknown): HandList | null {
  if (!Array.isArray(list)) return null;
  return { hands: strings(list), version: typeof v === 'number' && Number.isInteger(v) ? v : 0 };
}

/** A list of strings in an answer, keeping only those `keep` accepts (anything else: none). */
function strings<T extends string>(v: unknown, keep: (s: string) => s is T): T[];
function strings(v: unknown): string[];
function strings(v: unknown, keep: (s: string) => boolean = () => true): string[] {
  return Array.isArray(v) ? [...new Set(v.filter((x): x is string => typeof x === 'string' && x !== '' && keep(x)))] : [];
}
const isControl = (s: string): s is Control => (CONTROLS as readonly string[]).includes(s);

/** The hands raised now, from the call's `hands` message (`{"t":"hands","hands":[...],"version":n}`), or null for
 * anything else. */
export function handsOf(bytes: Uint8Array | string): HandList | null {
  let m: unknown;
  try {
    m = JSON.parse(typeof bytes === 'string' ? bytes : new TextDecoder().decode(bytes));
  } catch {
    return null;
  }
  if (!m || typeof m !== 'object' || (m as Record<string, unknown>).t !== 'hands') return null;
  return handList((m as Record<string, unknown>).version, (m as Record<string, unknown>).hands);
}

/** The most attempts a page makes, whatever the answer says (the registry's max). */
export const MAX_ATTEMPTS = 10;

/** The LiveKit room of a join answer (`room: { service: 'livekit', url, token }`, row f-video-livekit), or null: the
 * server must be `wss` (or `ws` to a loopback host only), carry no user part, path or query, and be on the block's
 * hosts; the token must be a non-empty string. Anything else joins nothing. */
export function liveRoom(ok: boolean, body: unknown, hosts: readonly string[]): LiveRoom | null {
  if (!ok || !body || typeof body !== 'object') return null;
  const room = (body as Record<string, unknown>).room;
  if (!room || typeof room !== 'object') return null;
  const { service, url, token, screen_share, reconnect, expires_at, controls, backgrounds, hands, hands_version, watcher, shown, rating, assistant } = room as Record<string, unknown>;
  if (service !== 'livekit' || typeof url !== 'string' || typeof token !== 'string' || token === '') return null;
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return null;
  }
  if (u.username || u.password || u.search || (u.pathname !== '/' && u.pathname !== '')) return null;
  const scheme = u.protocol === 'wss:' || (u.protocol === 'ws:' && LOOPBACK_HOSTS.has(u.hostname));
  if (!scheme || !hosts.includes(u.hostname)) return null;
  const n = (reconnect as Record<string, unknown> | null | undefined)?.attempts;
  const attempts = typeof n === 'number' && Number.isInteger(n) ? Math.max(0, Math.min(MAX_ATTEMPTS, n)) : 0;
  const end = typeof expires_at === 'string' ? Date.parse(expires_at) : NaN;
  const watching = watcher === true;
  return {
    url: `${u.protocol}//${u.host}`,
    token,
    // a watcher shares nothing and has no controls, whatever else the answer says
    screenShare: !watching && screen_share === true,
    watcher: watching,
    shown: watching && shown !== false,
    attempts,
    ...(Number.isFinite(end) ? { expiresAt: end } : {}),
    controls: watching ? [] : strings(controls, isControl),
    backgrounds: strings(backgrounds),
    hands: handList(hands_version, hands) ?? { hands: [], version: 0 },
    rating: !watching && rating === true,
    assistant: !watching && assistant === true,
  };
}

const LOOPBACK_HOSTS = new Set(['localhost', '127.0.0.1', '[::1]']);

/** What the watch route answered (row k-call-guests): a room to watch (only a watcher's: `room.watcher` true), the
 * time watching opens (`opens_at`, ms since the epoch: before the join window), or null (refused, or nothing usable). */
export type WatchAnswer = { live: LiveRoom } | { opensAt: number } | null;

export function watchAnswer(ok: boolean, body: unknown, hosts: readonly string[]): WatchAnswer {
  if (!ok || !body || typeof body !== 'object') return null;
  const live = liveRoom(ok, body, hosts);
  if (live) return live.watcher ? { live } : null;
  const at = (body as Record<string, unknown>).opens_at;
  const t = typeof at === 'string' ? Date.parse(at) : NaN;
  return Number.isFinite(t) ? { opensAt: t } : null;
}

/** Staff watching, by the participant attribute their token carries (`role: watcher`, set by the server). */
export function isWatcher(p: unknown): boolean {
  const a = p && typeof p === 'object' ? (p as { attributes?: unknown }).attributes : undefined;
  return !!a && typeof a === 'object' && (a as Record<string, unknown>).role === 'watcher';
}

/** One of an organiser's guest links as the list answers it (row k-call-guests part 3): never its secret. */
export type GuestLink = { id: string; expiresAt: number; revoked: boolean; joins: number };

/** The guest links of a list answer, newest first as the server sends them; an item it cannot read is left out. */
export function guestLinks(body: unknown): GuestLink[] {
  const items = body && typeof body === 'object' ? (body as { items?: unknown }).items : undefined;
  if (!Array.isArray(items)) return [];
  return items.flatMap((i) => {
    const o = i && typeof i === 'object' ? (i as Record<string, unknown>) : {};
    const at = typeof o.expires_at === 'string' ? Date.parse(o.expires_at) : NaN;
    if (typeof o.id !== 'string' || !Number.isFinite(at)) return [];
    return [{ id: o.id, expiresAt: at, revoked: typeof o.revoked_at === 'string', joins: typeof o.joins === 'number' ? o.joins : 0 }];
  });
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const LINK = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.[0-9a-f]{64}$/;

/** An agency's name as the app's address carries it (`?tenant=`): the name of its look's files, never a secret. */
export const AGENCY_NAME = /^[a-z0-9][a-z0-9-]{0,62}$/;

/** The guest's address for a link just made: this app's address with the mark `?guest` (naming the agency, as this
 *  page's own address does, so the guest's page shows its look) and, after `#`, the agency's id and the link. The
 *  fragment never reaches a server (no log or referrer carries it); the guest's page sends it only in the body of its
 *  join. Null for an answer that is not a link: nothing to hand out. */
export function guestAddress(href: string, body: unknown): { id: string; address: string; expiresAt: number } | null {
  const o = body && typeof body === 'object' ? (body as Record<string, unknown>) : {};
  const at = typeof o.expires_at === 'string' ? Date.parse(o.expires_at) : NaN;
  if (typeof o.id !== 'string' || typeof o.tenant !== 'string' || !UUID.test(o.tenant) || typeof o.link !== 'string' || !LINK.test(o.link) || !Number.isFinite(at)) return null;
  const u = new URL(href);
  const name = u.searchParams.get('tenant') ?? '';
  const mark = AGENCY_NAME.test(name) ? `guest=${name}` : 'guest';
  return { id: o.id, address: `${u.origin}${u.pathname}?${mark}#${o.tenant}.${o.link}`, expiresAt: at };
}
