// G-PCL-2: the count on a navigation item's icon, platform-neutral (web and native draw it like the bell). `unread`
// reads the inbox query's unread messages as the bell does; `total` reads a query's `total`, `to_book` a bookings query's
// `to_book`. The badge text follows the inbox block's rule ("99+" over the most it writes out, nothing at 0 or when the
// read failed).
import { useEffect, useState } from 'react';
import { interpolate, type Inbox } from '@s4/runtime';
import type { DocNavBadge } from '@s4/schema';
import { useInbox, type InboxApi } from '../blocks/inbox/live.ts';
import { countLabel, unreadCount } from '../blocks/inbox/logic.ts';

export type BadgeApi = {
  query(id: string, args: Record<string, string>): Promise<{ total?: number } | { error: unknown }> | unknown;
} & Partial<InboxApi>;

/** An inbox read's unread count as a badge. */
const unreadText = (r: Inbox | { error: unknown } | null): string => (r && !('error' in r) ? countLabel(unreadCount(r.items), r.more, r.badge_max) : '');

/** The badge text for one item: '' when there is nothing to show. */
export async function badgeText(api: BadgeApi, b: DocNavBadge): Promise<string> {
  try {
    if (b.count === 'unread') {
      return unreadText(api.inbox ? await api.inbox(b.query, { unread: true }) : null);
    }
    const r: any = await Promise.resolve(api.query(b.query, {}));
    if (b.count === 'to_book') return r && !('error' in r) && typeof r.to_book === 'number' ? countLabel(r.to_book) : '';
    return r && !('error' in r) && typeof r.total === 'number' ? countLabel(r.total) : '';
  } catch {
    return '';
  }
}

/** G-PCL-12: where an item's count sits: at the end of the row in a sidebar (a list, where a count on the icon runs into
 *  the label), on the icon in a rail and in tabs. */
export const badgeAtEnd = (pattern: string): boolean => pattern === 'sidebar';

/** The item's accessible name: its label, with the count when there is one ("Tasks, 3"). */
export const badgeName = (label: string, badge: string, text: string | undefined): string => (badge ? interpolate(text ?? '{label}, {n}', { label, n: badge }) : label);

/** One item's badge text, read again when `tick` changes (a new page or a refresh), an unread count also by
 *  itself (`useInbox`); '' without a badge. */
export function useNavBadge(api: BadgeApi, b: DocNavBadge | undefined, tick: unknown): string {
  const [text, setText] = useState('');
  const unread = b?.count === 'unread';
  const read = useInbox(api, unread ? b?.query : undefined, true, tick);
  useEffect(() => {
    let on = true;
    if (!b || unread) return setText('');
    badgeText(api, b).then((t) => on && setText(t));
    return () => void (on = false);
  }, [b?.query, b?.count, tick]);
  return unread ? unreadText(read) : text;
}
