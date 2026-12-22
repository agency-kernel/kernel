// The shell's inbox bell on the web (k-kb-inbox-bell): a link to the inbox page with the signed-in person's unread
// count, read through the inbox query as the inbox block reads it (the kernel decides whose messages; Cedar the query).
import { useEffect, useState } from 'react';
import type { Inbox } from '@s4/runtime';
import { toHash } from '@s4/runtime/host';
import type { DocBell, ReasonCode } from '@s4/schema';
import { Icon } from '../icons.tsx';
import { bellState } from './bell.ts';

type InboxApi = { inbox(id: string, o: { unread?: boolean }): Promise<Inbox | { error: ReasonCode }> };

export function Bell({ bell, api, strings, tick, locale }: { bell: DocBell; api: InboxApi; strings: Record<string, string>; tick: unknown; locale?: string }) {
  const [read, setRead] = useState<Inbox | { error: ReasonCode } | null>(null);
  useEffect(() => {
    let on = true;
    api.inbox(bell.query, { unread: true }).then((r) => on && setRead(r));
    return () => void (on = false);
  }, [bell.query, tick]);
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
