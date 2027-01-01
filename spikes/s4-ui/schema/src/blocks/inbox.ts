// `inbox@1` (G34): the signed-in person's own messages, newest first, each read or unread; opening one marks it read.
// `query` is a tenant query of kind `inbox`: it is what Cedar decides (a role that may not read it gets no block), and
// the kernel decides everything else (whose messages, which records the reader still sees, who may mark them).
import { z } from 'zod';
import { Label } from '../common.ts';
import { QueryRef, RouteRef } from '../refs.ts';

/** At most this many messages a block shows (the kernel caps one read too: `messaging.inbox_max`). */
export const INBOX_MAX_ITEMS = 50;

/** The page that shows a record of `entity` a message is about, opened with the record's id as `arg` (default `id`). */
export const InboxRecordPage = z
  .object({
    entity: z.string().regex(/^[a-z_][a-z0-9_]*$/),
    route: RouteRef,
    arg: z.string().regex(/^[a-z_][a-z0-9_]*$/).optional(),
  })
  .strict();

export const InboxProps = z
  .object({
    query: QueryRef,
    title: Label.optional(),
    /** Only the messages not yet read (the read model's `?unread=true`). Default: all, unread ones marked. */
    unread_only: z.boolean().optional(),
    /** How many messages to show, newest first (default 10). */
    max: z.number().int().min(1).max(INBOX_MAX_ITEMS).optional(),
    /** Messages under a heading for the day they were sent: today, earlier this week (from Monday), older. */
    group_by_day: z.boolean().optional(),
    /** Where a message opens the record it is about, per entity. `route` is a reference: an entry whose page this
     *  principal may not open is dropped, and those messages have no link. */
    record_pages: z.array(InboxRecordPage).max(20).optional(),
  })
  .strict();
export type InboxProps = z.infer<typeof InboxProps>;
