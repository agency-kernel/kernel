// The inbox block's logic (G34), shared by the web and native renderers: which messages show, a message's text in the
// reader's language, the unread count and the list after a mark.
import { interpolate, type InboxMessage } from '@s4/runtime';
import { toHash } from '@s4/runtime/host';
import { INBOX_MAX_ITEMS, type InboxProps } from '@s4/schema';

/** Messages shown when the block does not say (`max`). */
export const INBOX_DEFAULT_MAX = 10;

/** How many to show: the block's `max`, else the default, never above INBOX_MAX_ITEMS or below 1. */
export const inboxMax = (max: unknown): number =>
  typeof max === 'number' && Number.isInteger(max) ? Math.min(Math.max(max, 1), INBOX_MAX_ITEMS) : INBOX_DEFAULT_MAX;

/** The messages to show, newest first as the kernel sends them (with `unread_only` the kernel sends only unread ones;
 * one opened here stays listed, now read, until the next read). */
export const shownMessages = (items: readonly InboxMessage[], max: number): InboxMessage[] => items.slice(0, max);

/** A message's text: the agency's own words when the kernel sends them, else its template in the reader's language with its parameters; a template the document has no text
 * for reads as the generic `inbox.message` (never the raw key). */
export function messageText(m: InboxMessage, text: (key: string) => string | undefined): string {
  if (m.text) return m.text;
  const t = m.template ? text(m.template) : undefined;
  return t !== undefined ? interpolate(t, m.params) : (text('inbox.message') ?? 'inbox.message');
}

/** How many of the messages are not read. */
export const unreadCount = (items: readonly InboxMessage[]): number => items.filter((m) => !m.read).length;

/** The highest count written out when the server names none (an older one, or a count that is not the inbox's). */
export const BADGE_MAX = 99;

/** The count as the badge shows it: "99+" over `max` (the agency's `messaging.inbox_badge_max`), nothing at 0. With `more` (the kernel has older messages than this
 * read returned) the count is a lower bound, so it reads "n+": never a partial count shown as the total. */
export const countLabel = (n: number, more = false, max = BADGE_MAX): string => (n <= 0 ? '' : n > max ? `${max}+` : more ? `${n}+` : String(n));

/** The list with message `id` replaced by the kernel's answer to a mark (read or unread again). */
export const withMark = (items: readonly InboxMessage[], item: InboxMessage): InboxMessage[] => items.map((m) => (m.id === item.id ? item : m));

/** Where a message opens the record it is about (the block's `record_pages`), or nothing when no page shows that entity. */
export function recordHref(m: InboxMessage, pages: InboxProps['record_pages']): string | undefined {
  const o = pages?.find((x) => x.entity === m.entity);
  return o && m.record_id ? toHash(o.route, { [o.arg ?? 'id']: m.record_id }) : undefined;
}

/** A new read of the unread messages while one is open: opening it marked it read, so the read no longer has it; it
 *  stays where it was, now read, until it is closed. */
export function keepOpen(prev: readonly InboxMessage[] | null, next: readonly InboxMessage[], open: string | null): InboxMessage[] {
  const at = open === null || next.some((m) => m.id === open) ? -1 : (prev ?? []).findIndex((m) => m.id === open);
  if (at < 0) return [...next];
  const kept = prev![at];
  const i = next.findIndex((m) => (m.sent_at ?? '') < (kept.sent_at ?? ''));
  return i < 0 ? [...next, kept] : [...next.slice(0, i), kept, ...next.slice(i)];
}

/** A new read of the newest messages over a list the reader had grown with older ones: those older than the new
 *  read's last stay, once each, unless the new read has them all. */
export function keepOlder(prev: readonly InboxMessage[] | null, next: readonly InboxMessage[], more: boolean): InboxMessage[] {
  const last = next[next.length - 1];
  if (!more || !last || !prev) return [...next];
  const had = prev.findIndex((m) => m.id === last.id);
  const older = had >= 0 ? prev.slice(had + 1) : prev.filter((m) => (m.sent_at ?? '') < (last.sent_at ?? ''));
  const fresh = new Set(next.map((m) => m.id));
  return [...next, ...older.filter((m) => !fresh.has(m.id))];
}

export type DayGroup = 'today' | 'this_week' | 'older';

/** The calendar day of an instant in `zone` (the agency's; none: the reader's), as whole days since 1970. */
const dayOf = (at: Date, timeZone?: string): number => Date.parse(new Intl.DateTimeFormat('en-CA', { timeZone, year: 'numeric', month: '2-digit', day: '2-digit' }).format(at)) / 86_400_000;

/** Whether a message was sent today, earlier in the week that began on Monday, or before that. */
export function dayGroup(sentAt: string | null, now: Date, zone?: string): DayGroup {
  if (!sentAt) return 'older';
  const [sent, today] = [dayOf(new Date(sentAt), zone), dayOf(now, zone)];
  if (sent >= today) return 'today';
  // 1970-01-01 was a Thursday, the fourth day of its week
  return sent >= today - ((today + 3) % 7) ? 'this_week' : 'older';
}

/** The messages under the heading of their day, in their order; an empty group is left out. */
export function byDay(items: readonly InboxMessage[], now: Date, zone?: string): { group: DayGroup; items: InboxMessage[] }[] {
  const out: { group: DayGroup; items: InboxMessage[] }[] = [];
  for (const m of items) {
    const group = dayGroup(m.sent_at, now, zone);
    const at = out.find((g) => g.group === group);
    if (at) at.items.push(m);
    else out.push({ group, items: [m] });
  }
  return out;
}

/** Marks everything shown read: up to the newest message shown, again while the kernel says it stopped at its bound
 *  and still marked some. Answers the refusal, if any. */
export async function readAll<E>(call: (until?: string) => Promise<{ ok: true; marked: number; more: boolean } | { ok: false; error: E }>, items: readonly InboxMessage[]): Promise<E | null> {
  const until = items[0]?.sent_at ?? undefined;
  for (;;) {
    const r = await call(until);
    if (!r.ok) return r.error;
    if (!r.more || r.marked === 0) return null;
  }
}
