// The inbox block's logic (G34), shared by the web and native renderers: which messages show, a message's text in the
// reader's language, the unread count and the list after a mark.
import { interpolate, type InboxMessage } from '@s4/runtime';
import { INBOX_MAX_ITEMS } from '@s4/schema';

/** Messages shown when the block does not say (`max`). */
export const INBOX_DEFAULT_MAX = 10;

/** How many to show: the block's `max`, else the default, never above INBOX_MAX_ITEMS or below 1. */
export const inboxMax = (max: unknown): number =>
  typeof max === 'number' && Number.isInteger(max) ? Math.min(Math.max(max, 1), INBOX_MAX_ITEMS) : INBOX_DEFAULT_MAX;

/** The messages to show, newest first as the kernel sends them (with `unread_only` the kernel sends only unread ones;
 * one opened here stays listed, now read, until the next read). */
export const shownMessages = (items: readonly InboxMessage[], max: number): InboxMessage[] => items.slice(0, max);

/** A message's text: its template in the reader's language with its parameters; a template the document has no text
 * for reads as the generic `inbox.message` (never the raw key). */
export function messageText(m: InboxMessage, text: (key: string) => string | undefined): string {
  const t = m.template ? text(m.template) : undefined;
  return t !== undefined ? interpolate(t, m.params) : (text('inbox.message') ?? 'inbox.message');
}

/** How many of the messages are not read. */
export const unreadCount = (items: readonly InboxMessage[]): number => items.filter((m) => !m.read).length;

/** The count as the badge shows it: "99+" over 99, nothing at 0. With `more` (the kernel has older messages than this
 * read returned) the count is a lower bound, so it reads "n+": never a partial count shown as the total. */
export const countLabel = (n: number, more = false): string => (n <= 0 ? '' : n > 99 ? '99+' : more ? `${n}+` : String(n));

/** The list with message `id` replaced by the kernel's answer to a mark (read or unread again). */
export const withMark = (items: readonly InboxMessage[], item: InboxMessage): InboxMessage[] => items.map((m) => (m.id === item.id ? item : m));
