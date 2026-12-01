import { z } from 'zod';
import { Args, Label } from '../common.ts';
import { QueryRef } from '../refs.ts';

/** What a `history` query reads: the kernel's trail entry (`GET /v1/history/{entity}/{id}`), the same for every entity. */
export const HISTORY_FIELDS = ['id', 'at', 'action', 'by_me', 'cause', 'from_state', 'to_state', 'inputs'] as const;
/** The history of one record (its trail, newest first): action, actor, state change and the command's inputs, all
 * labelled from the entity metadata. `query` is a tenant query of kind `history`. */
export const HistoryProps = z
  .object({
    query: QueryRef,
    args: Args.optional(),
    title: Label.optional(),
    /** Actions whose entries are shown (all when absent), e.g. only commands. */
    actions: z.array(z.string()).max(20).optional(),
  })
  .strict();
