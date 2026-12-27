// The guest's join page (row k-call-guests part 4), its logic: no I/O here. A guest opens the address an organiser
// handed out (`guestAddress`, logic.ts): this app's address with the mark `?guest` (naming the agency, for its look)
// and, after `#`, the agency's id and the link. The page reads the fragment, never puts it in a URL, and sends it
// only in the body of `POST /v1/guest-join`.
import { AGENCY_NAME, liveRoom, type LiveRoom } from './logic.ts';

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const LINK = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.[0-9a-f]{64}$/;

/** Whether the app's address is a guest's (the mark `guest` in its query): the guest's page, nothing of the app. */
export function isGuestAddress(search: string): boolean {
  return new URLSearchParams(search).has('guest');
}

/** The agency's name the guest's address carries (`?guest=<name>`), for its look's files; '' when none. */
export function guestAgency(search: string): string {
  const name = new URLSearchParams(search).get('guest') ?? '';
  return AGENCY_NAME.test(name) ? name : '';
}

/** What the guest's join sends: the agency's id and the link, from the fragment (`#<tenant>.<link id>.<secret>`), or
 *  null when the fragment is not that (nothing is asked: the page says the one refusal line). */
export function guestOf(hash: string): { tenant: string; link: string } | null {
  const f = hash.startsWith('#') ? hash.slice(1) : hash;
  const dot = f.indexOf('.');
  if (dot < 0) return null;
  const tenant = f.slice(0, dot).toLowerCase();
  const link = f.slice(dot + 1).toLowerCase();
  return UUID.test(tenant) && LINK.test(link) ? { tenant, link } : null;
}

/** The guest's room: camera and microphone only, whatever else the answer says (no screen to share, no controls,
 *  no hands, no rating), in the call as a guest. */
export type GuestRoom = { live: LiveRoom; until: number };

/** What the join answered: a room (`room.guest` true), the time the call opens (`opens_at`, before the window), the
 *  one refusal (any refusal, a body this page cannot use included), or a failure to say as one (the server or the
 *  network failed: asking again may work). */
export type GuestAnswer = { room: GuestRoom } | { opensAt: number } | 'refused' | 'failed';

export function guestAnswer(status: number, body: unknown): GuestAnswer {
  if (status === 0 || status >= 500) return 'failed';
  if (status !== 200 || !body || typeof body !== 'object') return 'refused';
  const o = body as Record<string, unknown>;
  const opens = typeof o.opens_at === 'string' ? Date.parse(o.opens_at) : NaN;
  if (Number.isFinite(opens) && !('room' in o)) return { opensAt: opens };
  const room = o.room && typeof o.room === 'object' ? (o.room as Record<string, unknown>) : null;
  if (!room || room.guest !== true || typeof room.url !== 'string') return 'refused';
  // the server is the platform's own video server, never an agency's join field: its own host is the one allowed;
  // the other checks (wss, or ws to a loopback host; no user part, path or query) stay
  let host: string;
  try {
    host = new URL(room.url).hostname;
  } catch {
    return 'refused';
  }
  const live = liveRoom(true, body, [host]);
  const until = typeof o.until === 'string' ? Date.parse(o.until) : NaN;
  if (!live || !Number.isFinite(until)) return 'refused';
  return {
    room: {
      live: { ...live, screenShare: false, watcher: false, shown: false, controls: [], backgrounds: [], hands: { hands: [], version: 0 }, rating: false },
      until,
    },
  };
}

/** The language of the guest's page: the first of the browser's languages the agency writes in, else the agency's
 *  first one, else English. */
export function guestLanguage(agency: readonly string[], browser: readonly string[]): string {
  for (const b of browser) {
    const l = b.split('-')[0].toLowerCase();
    if (agency.includes(l)) return l;
  }
  return agency[0] ?? 'en';
}

/** The guest file the app's build writes beside the agency's look (`theme/<name>/guest.json`): its languages and, per
 *  language, the call's words (`video.*`), or null for anything else. */
export type GuestFile = { locales: string[]; strings: Record<string, Record<string, string>> };
export function guestFile(j: unknown): GuestFile | null {
  if (!j || typeof j !== 'object') return null;
  const { locales, strings } = j as Record<string, unknown>;
  if (!Array.isArray(locales) || !locales.every((l) => typeof l === 'string') || !strings || typeof strings !== 'object') return null;
  return { locales: locales as string[], strings: strings as Record<string, Record<string, string>> };
}
