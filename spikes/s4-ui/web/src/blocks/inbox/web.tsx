// The inbox block on the web (G34): the signed-in person's own messages, newest first, unread ones marked. Opening a
// message shows it whole and marks it read through the kernel; it can be marked unread again. The block decides
// nothing: the query is Cedar's, the rows and every mark are the kernel's. The list keeps itself up to date (`live.ts`);
// a message links to the record it is about where the page names one for its entity (`record_pages`).
import { Fragment, useEffect, useRef, useState } from 'react';
import { bothTimes, formatValue, countText, interpolate, type InboxMessage } from '@s4/runtime';
import { readTick, type NodeProps } from '@s4/runtime/host';
import type { InboxProps, ReasonCode } from '@s4/schema';
import { inboxChanged, useInbox, type InboxApi } from './live.ts';
import { byDay, countLabel, inboxMax, keepOlder, keepOpen, messageText, readAll, recordHref, shownMessages, unreadCount, withMark } from './logic.ts';
import './styles.css';

/** A mark the server never answered: said like a refusal, and the reader can try again. */
const UNREACHABLE: ReasonCode = { code: 'network.unreachable', params: {} };

export function InboxBlock({ node, ctx }: NodeProps) {
  const p = node.props as Omit<InboxProps, 'title'> & { title?: string };
  // both data APIs (records and mock) read and mark the inbox the same way
  const api = ctx.api as unknown as InboxApi & {
    markInbox(id: string, read: boolean): Promise<{ ok: true; item: InboxMessage } | { ok: false; error: ReasonCode }>;
    readInbox(until?: string): Promise<{ ok: true; marked: number; more: boolean } | { ok: false; error: ReasonCode }>;
  };
  const [items, setItems] = useState<InboxMessage[] | null>(null);
  const [more, setMore] = useState(false);
  const [badgeMax, setBadgeMax] = useState<number | undefined>(undefined);
  // how many steps of `max` show: one more at each "Show older messages"
  const [steps, setSteps] = useState(1);
  const [readError, setReadError] = useState<ReasonCode | null>(null);
  const [markError, setMarkError] = useState<ReasonCode | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => void (gone.current = true);
  }, []);
  const read = useInbox(api, p.query, p.unread_only === true, readTick(ctx));
  const openNow = useRef(open);
  openNow.current = open;
  const itemsNow = useRef(items);
  itemsNow.current = items;
  useEffect(() => {
    if (!read) return;
    if ('error' in read) return setReadError(read.error);
    setReadError(null);
    const next = keepOlder(itemsNow.current, read.items, read.more);
    // older ones stayed below the new read: what is known of those below them stays too
    if (next.length === read.items.length) setMore(read.more);
    setItems((cur) => (p.unread_only ? keepOpen(cur, next, openNow.current) : next));
    setBadgeMax(read.badge_max);
  }, [read]);

  const text = (k: string) => ctx.doc.strings[k];
  const reason = (e: ReasonCode) => interpolate(ctx.s(`reason.${e.code}`), e.params);
  const mark = async (m: InboxMessage, read: boolean) => {
    const r = await api.markInbox(m.id, read).catch(() => ({ ok: false as const, error: UNREACHABLE }));
    if (gone.current) return;
    if (r.ok) setItems((cur) => (cur ? withMark(cur, r.item) : cur));
    else setMarkError(r.error);
    // the bell and the counts follow; a message whose record the reader lost is refused above and gone here
    inboxChanged();
  };
  const markAll = async () => {
    setBusy(true);
    setMarkError(null);
    const refused = await readAll((until) => api.readInbox(until), items ?? []).catch(() => UNREACHABLE);
    if (!gone.current) {
      setBusy(false);
      setMarkError(refused);
    }
    inboxChanged();
  };
  /** One step more of the list: from what was read, else the next older ones from the kernel. */
  const showOlder = async () => {
    const have = items ?? [];
    const last = have[have.length - 1];
    if (have.length < inboxMax(p.max) * (steps + 1) && more && last) {
      setBusy(true);
      setReadError(null);
      const r = await api.inbox(p.query, { unread: p.unread_only === true, before: last }).catch(() => ({ error: UNREACHABLE }));
      if (gone.current) return;
      setBusy(false);
      if ('error' in r) return setReadError(r.error);
      setItems((cur) => [...(cur ?? []), ...r.items.filter((m) => !(cur ?? []).some((c) => c.id === m.id))]);
      setMore(r.more);
    }
    setSteps(steps + 1);
  };
  const toggle = (m: InboxMessage) => {
    const opening = open !== m.id;
    setOpen(opening ? m.id : null);
    setMarkError(null);
    if (opening && !m.read) void mark(m, true);
  };

  const id = `inbox-${node.id}`;
  const shown = items ? shownMessages(items, inboxMax(p.max) * steps) : [];
  const times = bothTimes(ctx.doc);
  const unread = items ? unreadCount(items) : 0;
  const error = markError ?? readError;
  const row = (m: InboxMessage) => {
    const isOpen = open === m.id;
    const body = `${id}-${m.id}`;
    const href = recordHref(m, p.record_pages);
    return (
      <li key={m.id} className="inbox-item" data-read={m.read} data-open={isOpen} data-id={m.id}>
        <button type="button" className="inbox-open" aria-expanded={isOpen} aria-controls={isOpen ? body : undefined} onClick={() => toggle(m)}>
          <span className="inbox-dot" aria-hidden="true" />
          {!m.read && <span className="sr-only-inbox">{ctx.s('inbox.unread')}: </span>}
          <span className="inbox-text">{messageText(m, text)}</span>
          {m.sent_at && <span className="inbox-when">{formatValue(m.sent_at, 'when', ctx.locale, times)}</span>}
        </button>
        {isOpen && (
          <div id={body} className="inbox-body">
            {href && (
              <a className="btn" href={href}>
                {ctx.s('inbox.open')}
              </a>
            )}
            {m.read && (
              <button type="button" className="btn" onClick={() => void mark(m, false)}>
                {ctx.s('inbox.mark_unread')}
              </button>
            )}
          </div>
        )}
      </li>
    );
  };
  return (
    <section className="inbox" aria-labelledby={`${id}-title`} data-node={node.id} aria-busy={items === null || undefined}>
      <div className="inbox-head">
        <h2 id={`${id}-title`}>{p.title ?? ctx.s('inbox.title')}</h2>
        {unread > 0 && (
          <span className="inbox-count" data-unread={unread}>
            {countText(ctx, 'inbox.unread_count', unread, undefined, { n: countLabel(unread, more, badgeMax) })}
          </span>
        )}
        {unread > 0 && (
          <button type="button" className="btn inbox-read-all" disabled={busy} onClick={() => void markAll()}>
            {ctx.s('inbox.read_all')}
          </button>
        )}
      </div>
      {error && <p role="alert">{reason(error)}</p>}
      {items !== null && shown.length === 0 && !error && <p className="inbox-empty">{ctx.s('inbox.empty')}</p>}
      {shown.length > 0 &&
        (p.group_by_day ? byDay(shown, new Date(), times.agency) : [{ group: null, items: shown }]).map((g) => (
          <Fragment key={g.group ?? ''}>
            {g.group && (
              <h3 id={`${id}-${g.group}`} className="inbox-day">
                {ctx.s(`inbox.${g.group}`)}
              </h3>
            )}
            <ul className="inbox-list" aria-labelledby={g.group ? `${id}-${g.group}` : undefined}>
              {g.items.map(row)}
            </ul>
          </Fragment>
        ))}
      {(more || (items?.length ?? 0) > shown.length) && shown.length > 0 && (
        <button type="button" className="btn inbox-older" disabled={busy} onClick={() => void showOlder()}>
          {ctx.s('inbox.show_older')}
        </button>
      )}
      {more && shown.length === 0 && !error && <p className="inbox-more">{ctx.s('inbox.more')}</p>}
    </section>
  );
}
