import { z } from 'zod';
import { Label, NodeId } from '../common.ts';

/** Saved views of the target table's entity: apply one (filter, columns, sort), save the current state. */
export const SavedViewsProps = z
  .object({
    targets: z.array(NodeId).length(1),
    title: Label.optional(),
    save: z.boolean().optional(),
  })
  .strict();
