// The inbox block on the web (G34): the signed-in person's own messages, newest first, unread ones marked. Opening a
// message shows it whole and marks it read through the kernel; it can be marked unread again. The block decides
// nothing: the query is Cedar's, the rows and every mark are the kernel's.
import { useEffect, useRef, useState } from 'react';
import { formatValue, countText, interpolate, type Inbox, type InboxMessage } from '@s4/runtime';
import type { NodeProps } from '@s4/runtime/host';
import type { ReasonCode } from '@s4/schema';
import { countLabel, inboxMax, messageText, shownMessages, unreadCount, withMark } from './logic.ts';
import './styles.css';

export function InboxBlock({ node, ctx }: NodeProps) {
  const p = node.props as { query: string; title?: string; unread_only?: boolean; max?: number };
  // both data APIs (records and mock) read and mark the inbox the same way
  const api = ctx.api as unknown as {
    inbox(id: string, o: { unread?: boolean }): Promise<Inbox | { error: ReasonCode }>;
    markInbox(id: string, read: boolean): Promise<{ ok: true; item: InboxMessage } | { ok: false; error: ReasonCode }>;
  };
  const [items, setItems] = useState<InboxMessage[] | null>(null);
  const [more, setMore] = useState(false);
  const [error, setError] = useState<ReasonCode | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => void (gone.current = true);
  }, []);
  useEffect(() => {
    let on = true;
    api.inbox(p.query, { unread: p.unread_only === true }).then((r) => {
      if (!on) return;
      if ('error' in r) return setError(r.error);
      setError(null);
      setItems(r.items);
      setMore(r.more);
    });
    return () => void (on = false);
  }, [p.query, p.unread_only, ctx.tick]);

  const text = (k: string) => ctx.doc.strings[k];
  const reason = (e: ReasonCode) => interpolate(ctx.s(`reason.${e.code}`), e.params);
  const mark = async (m: InboxMessage, read: boolean) => {
    const r = await api.markInbox(m.id, read);
    if (gone.current) return;
    if (!r.ok) return setError(r.error);
    setError(null);
    setItems((cur) => (cur ? withMark(cur, r.item) : cur));
  };
  const toggle = (m: InboxMessage) => {
    const opening = open !== m.id;
    setOpen(opening ? m.id : null);
    if (opening && !m.read) void mark(m, true);
  };

  const id = `inbox-${node.id}`;
  const shown = items ? shownMessages(items, inboxMax(p.max)) : [];
  const unread = items ? unreadCount(items) : 0;
  return (
    <section className="inbox" aria-labelledby={`${id}-title`} data-node={node.id} aria-busy={items === null || undefined}>
      <div className="inbox-head">
        <h2 id={`${id}-title`}>{p.title ?? ctx.s('inbox.title')}</h2>
        {unread > 0 && (
          <span className="inbox-count" data-unread={unread}>
            {countText(ctx, 'inbox.unread_count', unread, undefined, { n: countLabel(unread, more) })}
          </span>
        )}
      </div>
      {error && <p role="alert">{reason(error)}</p>}
      {items !== null && shown.length === 0 && !error && <p className="inbox-empty">{ctx.s('inbox.empty')}</p>}
      {shown.length > 0 && (
        <ul className="inbox-list">
          {shown.map((m) => {
            const isOpen = open === m.id;
            const body = `${id}-${m.id}`;
            return (
              <li key={m.id} className="inbox-item" data-read={m.read} data-open={isOpen} data-id={m.id}>
                <button type="button" className="inbox-open" aria-expanded={isOpen} aria-controls={isOpen ? body : undefined} onClick={() => toggle(m)}>
                  <span className="inbox-dot" aria-hidden="true" />
                  {!m.read && <span className="sr-only-inbox">{ctx.s('inbox.unread')}: </span>}
                  <span className="inbox-text">{messageText(m, text)}</span>
                  {m.sent_at && <span className="inbox-when">{formatValue(m.sent_at, 'when', ctx.locale)}</span>}
                </button>
                {isOpen && (
                  <div id={body} className="inbox-body">
                    {m.read && (
                      <button type="button" className="btn" onClick={() => void mark(m, false)}>
                        {ctx.s('inbox.mark_unread')}
                      </button>
                    )}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {more && <p className="inbox-more">{ctx.s('inbox.more')}</p>}
    </section>
  );
}
