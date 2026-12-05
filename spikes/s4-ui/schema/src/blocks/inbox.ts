// `inbox@1` (G34): the signed-in person's own messages, newest first, each read or unread; opening one marks it read.
// `query` is a tenant query of kind `inbox`: it is what Cedar decides (a role that may not read it gets no block), and
// the kernel decides everything else (whose messages, which records the reader still sees, who may mark them).
import { z } from 'zod';
import { Label } from '../common.ts';
import { QueryRef } from '../refs.ts';

/** At most this many messages a block shows (the kernel caps one read too: `messaging.inbox_max`). */
export const INBOX_MAX_ITEMS = 50;

export const InboxProps = z
  .object({
    query: QueryRef,
    title: Label.optional(),
    /** Only the messages not yet read (the read model's `?unread=true`). Default: all, unread ones marked. */
    unread_only: z.boolean().optional(),
    /** How many messages to show, newest first (default 10). */
    max: z.number().int().min(1).max(INBOX_MAX_ITEMS).optional(),
  })
  .strict();
export type InboxProps = z.infer<typeof InboxProps>;
