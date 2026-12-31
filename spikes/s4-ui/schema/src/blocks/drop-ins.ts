// `drop-ins@1` (f-permanences): the drop-in sessions offered to the signed-in person, those under way and the next one
// to come. `query` is a tenant query of kind `drop_ins`: Cedar decides it (a role that may not read it gets no block),
// and the kernel decides everything else (which sessions, for which audiences, followed by whom).
import { z } from 'zod';
import { Label } from '../common.ts';
import { QueryRef } from '../refs.ts';

export const DropInsProps = z
  .object({
    query: QueryRef,
    title: Label.optional(),
  })
  .strict();
export type DropInsProps = z.infer<typeof DropInsProps>;
