// The shell's inbox bell (k-kb-inbox-bell), platform-neutral: what the bell says for an inbox read. The count comes
// from the inbox read model (unread messages only), the badge text from the inbox block's own rule.
import { interpolate, pluralTemplate, type Inbox } from '@s4/runtime';
import { countLabel, unreadCount } from '../blocks/inbox/logic.ts';

/** The bell's badge ('' when nothing is unread or the read failed) and its accessible name; `oneText` (the
 *  `.one` string) where the locale reads the count as one (G-PCL-7). */
export function bellState(read: Inbox | { error: unknown } | null, label: string, unreadText: string | undefined, oneText?: string, locale = 'en'): { badge: string; name: string } {
  const n = read && !('error' in read) ? unreadCount(read.items) : 0;
  const badge = read && !('error' in read) ? countLabel(n, read.more, read.badge_max) : '';
  return { badge, name: badge && unreadText ? interpolate(pluralTemplate(locale, n, unreadText, oneText), { label, n: badge }) : label };
}
