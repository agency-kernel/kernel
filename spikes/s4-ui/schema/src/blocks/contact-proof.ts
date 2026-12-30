// `contact-proof@1` (k-contact-verify-screen): the reader proves a contact of their own record with a code. It sends a
// code to what the record holds now, then checks the one typed (`POST /v1/records/{entity}/{id}/contact-code` and
// `/check`); the kernel alone decides who may (the record's own person) and where codes go. The field must be one of
// the entity's `unique_contacts`: the compiler gives the block the column that holds its proof.
import { z } from 'zod';
import { Args, Label } from '../common.ts';
import { QueryRef } from '../refs.ts';

export const ContactProofProps = z
  .object({
    /** The reader's own record: a query of kind `one` (e.g. `args: { self: "true" }`). */
    query: QueryRef,
    args: Args.optional(),
    /** The contact it proves, one of the entity's `unique_contacts.fields` (e.g. `email`). */
    field: z.string().regex(/^[a-z][a-z0-9_]*$/),
    title: Label.optional(),
  })
  .strict();
export type ContactProofProps = z.infer<typeof ContactProofProps>;
