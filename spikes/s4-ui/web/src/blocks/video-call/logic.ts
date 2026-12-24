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
  /** The controls this person gets, the agency's background pictures (names) and the hands raised when they joined. */
  controls: readonly Control[];
  backgrounds: readonly string[];
  hands: HandList;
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
  const { service, url, token, screen_share, reconnect, expires_at, controls, backgrounds, hands, hands_version } = room as Record<string, unknown>;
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
  return {
    url: `${u.protocol}//${u.host}`,
    token,
    screenShare: screen_share === true,
    attempts,
    ...(Number.isFinite(end) ? { expiresAt: end } : {}),
    controls: strings(controls, isControl),
    backgrounds: strings(backgrounds),
    hands: handList(hands_version, hands) ?? { hands: [], version: 0 },
  };
}

const LOOPBACK_HOSTS = new Set(['localhost', '127.0.0.1', '[::1]']);
