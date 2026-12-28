// `bulk-bar@1` (back-office block B3): the commands a table's selected rows can take at once. It reads the target
// table's selection from page state (`selection:<table>`, set by the table's selection column) and sends one bulk
// job per action (`/v1/bulk/{entity}/{command}`, items `{ id }`); the server judges each item as the single command
// would. Each action is pruned with its command; a bar with none left, or whose table is not sent, is not sent.
// G-PCW-40: an action asks for values once (`ask`) and sends fixed ones (`values`, `{ today: true }` the agency's day),
// as every item's inputs; an `update` action sends them as every item's fields with the version of the row the person
// picked (`selection_versions:<table>`), each item judged as that record's single update.
// G-PCW-53: a `call` action posts a declared module route that takes the picked rows as `ids` (its path filled from
// `args`, `values` and what it asks in the body), the route judging each as its single form; pruned with the route.
// G-PCW-51: an action's `show_if` is read for each picked row; the rows it does not hold for are left out and listed.
// Prototype against the planned F0-a layout: shared types are passed in until the split lands.
import { z } from 'zod';
import { Cel, essential } from '../common.ts';

/** Most rows one bulk action sends. */
export const BULK_MAX_ITEMS = 200;
/** Most values one action asks for. */
export const BULK_MAX_ASK = 4;
export const selectionKey = (table: string) => `selection:${table}`;
/** The version of each picked row, as the person saw it (a JSON object, id to version). */
export const versionsKey = (table: string) => `selection_versions:${table}`;
/** G-PCW-51: each picked row as the person saw it, with its name (a JSON object, id to `{ row, name }`), kept only
 *  while an action of a bar on the table has a `show_if`. */
export const rowsKey = (table: string) => `selection_rows:${table}`;
/** A value an action sends on every item: fixed, or the day it runs in the agency's zone. */
const Fixed = z.union([z.string().max(200), z.number(), z.boolean(), z.object({ today: z.literal(true) }).strict()]);

export function bulkBarProps(t: { Label: z.ZodTypeAny; NodeId: z.ZodTypeAny; CommandRef: z.ZodTypeAny; QueryRef: z.ZodTypeAny; CallRef: z.ZodTypeAny; Args: z.ZodTypeAny }) {
  /** G-PCW-50: one asked value. A reference is chosen with the form's ref-picker (`picker`: a records list of its
   *  target; `rows: every` reads the picked rows when its list depends on them), required for one; `multiline` asks a text over several lines (a detail). Essential: an ask whose picker
   *  the reader may not search denies its action (never a reference asked as a bare id, never an action without it). */
  const Ask = essential(
    z
      .object({
        field: z.string(),
        label: t.Label.optional(),
        required: z.boolean().optional(),
        /** `rows: every` (G-PCW-57): a list that depends on a field of each row offers what fits every picked row. */
        picker: essential(z.object({ query: t.QueryRef, placeholder: t.Label.optional(), rows: z.literal('every').optional() }).strict().optional()),
        multiline: z.boolean().optional(),
      })
      .strict()
      .refine((x) => !(x.picker && x.multiline), { message: 'an asked value is picked or written, not both' }),
  );
  return z
    .object({
      targets: z.array(t.NodeId).length(1),
      /** Each a blueprint command of the table's entity, run on every selected row. */
      actions: z
        .array(
          z
            .object({
              command: t.CommandRef.optional(),
              /** A plain update of the same fields on every row, each judged as that record's single update. */
              update: z.literal(true).optional(),
              /** A module route over the picked rows (`ids`), e.g. an onboarding step for each person. */
              call: t.CallRef.optional(),
              args: t.Args.optional(),
              label: t.Label.optional(),
              confirm: t.Label.optional(),
              danger: z.boolean().optional(),
              /** G-PCW-51: read for each picked row (`row`, and the page scope), as a row action's: a row it does not hold
               *  for is left out and listed as not concerned, the rest run; none passing disables the action. The server
               *  still judges each item. */
              show_if: Cel.optional(),
              /** Asked once before it runs (a command's inputs, an update's fields), sent on every item. */
              ask: essential(z.array(Ask).min(1).max(BULK_MAX_ASK).optional()),
              /** Sent on every item as they are. */
              values: z.record(z.string(), Fixed).optional(),
            })
            .strict()
            .refine((a) => [a.command, a.update, a.call].filter(Boolean).length === 1, { message: 'an action is a command, an update or a call' })
            .refine((a) => !(a.update || a.call) || a.label !== undefined, { message: 'an update or call action has a label' })
            .refine((a) => !a.args || !!a.call, { message: 'only a call takes args' })
            .refine((a) => !(a.ask ?? []).some((x) => x.field in (a.values ?? {})), { message: 'a field is asked or fixed, not both' }),
        )
        .min(1)
        .max(6),
    })
    .strict();
}
