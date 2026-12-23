// The shell's inbox bell on the web (k-kb-inbox-bell): a link to the inbox page with the signed-in person's unread
// count, read through the inbox query as the inbox block reads it (the kernel decides whose messages; Cedar the query)
// and kept up to date like it.
import { toHash } from '@s4/runtime/host';
import type { DocBell } from '@s4/schema';
import { useInbox, type InboxApi } from '../blocks/inbox/live.ts';
import { Icon } from '../icons.tsx';
import { bellState } from './bell.ts';

export function Bell({ bell, api, strings, tick, locale }: { bell: DocBell; api: InboxApi; strings: Record<string, string>; tick: unknown; locale?: string }) {
  const read = useInbox(api, bell.query, true, tick);
  const label = bell.label ?? strings['shell.bell'] ?? 'shell.bell';
  const { badge, name } = bellState(read, label, strings['shell.bell.unread'], strings['shell.bell.unread.one'], locale);
  const args = Object.fromEntries(Object.entries(bell.args ?? {}).map(([k, v]) => [k, v.replace(/^"|"$/g, '')]));
  return (
    <a className="btn shell-bell" href={toHash(bell.route, args)} aria-label={name} data-unread={badge || undefined}>
      <Icon name="bell" />
      {badge && (
        <span className="shell-bell-count" aria-hidden="true">
          {badge}
        </span>
      )}
    </a>
  );
}
