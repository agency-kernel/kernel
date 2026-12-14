// The shell's inbox bell (k-kb-inbox-bell), platform-neutral: what the bell says for an inbox read. The count comes
// from the inbox read model (unread messages only), the badge text from the inbox block's own rule.
import { interpolate, type Inbox } from '@s4/runtime';
import { countLabel, unreadCount } from '../blocks/inbox/logic.ts';

/** The bell's badge ('' when nothing is unread or the read failed) and its accessible name. */
export function bellState(read: Inbox | { error: unknown } | null, label: string, unreadText: string | undefined): { badge: string; name: string } {
  const badge = read && !('error' in read) ? countLabel(unreadCount(read.items), read.more) : '';
  return { badge, name: badge && unreadText ? interpolate(unreadText, { label, n: badge }) : label };
}
