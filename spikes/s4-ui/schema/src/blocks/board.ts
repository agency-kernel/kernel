import { z } from 'zod';
import { Args, essential, Label } from '../common.ts';
import { CallRef, QueryRef } from '../refs.ts';

/** Where the names of a board's columns or cards come from: a list, its rows by `key` (default `id`), named by `label`
 *  (one field, or several joined by a space). */
const Names = z.object({ query: QueryRef, args: Args.optional(), key: z.string().optional(), label: z.union([z.string(), z.array(z.string()).min(1).max(3)]) }).strict();

/** `board@1` (k-assign-board-ui): columns of cards, moved by drag, keyboard or tap, then saved. A declared module route
 *  (`read`, a GET call) proposes where each card goes and why, and writes nothing; "Propose" asks it again. Its answer
 *  is a placement: `{ version, parts: [{ occurrence_id, provider_id, frozen, pupils: [{ party_id, because }] }], left,
 *  truncated }` (who works with whom in a group session: a part per tutor). `save` (a PUT call on the same args) keeps
 *  the board on the version shown; without it, or for a reader who may not make it, the board is read only. A frozen
 *  column keeps its cards. Records API only. */
export const BoardProps = z
  .object({
    read: z.object({ call: CallRef, args: Args.optional() }).strict(),
    save: z.object({ call: CallRef, label: Label.optional() }).strict().optional(),
    title: Label.optional(),
    /** A column is named by its owner (a part by its tutor); a card by its own record. Essential: a reader who may not
     *  read the names gets no board. */
    columns: essential(Names),
    cards: essential(Names),
    /** The column of the cards placed in no other. */
    left: z.object({ label: Label }).strict().optional(),
    propose: z.object({ label: Label }).strict().optional(),
  })
  .strict();
