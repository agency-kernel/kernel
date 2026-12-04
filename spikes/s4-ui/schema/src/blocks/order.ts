// `order@1` (gap G98): the display order of one list's rows (sibling records with an int order field, `sort_order`
// by default), reordered by dragging a row's handle or with the keyboard on it. Only the rows whose order value
// changes are written, each through the configured update command with its version; the page then re-reads. Without
// the command (not configured, or not the reader's: pruned with it) the list shows no handles. `highlight` names a
// row to mark (a binding: the row the page was just sent back to after a create, e.g. `params.created`).
// Prototype against the planned F0-a layout: shared types are passed in until the schema split lands.
import { z } from 'zod';

/** Most rows the block reorders; a longer list is shown read-only (paging would hide neighbours). */
export const ORDER_MAX_ROWS = 200;

export function orderProps(t: { Label: z.ZodTypeAny; QueryRef: z.ZodTypeAny; CommandRef: z.ZodTypeAny; Args: z.ZodTypeAny; BindingRef: z.ZodTypeAny }) {
  return z
    .object({
      /** A records list of the siblings to order. */
      query: t.QueryRef,
      args: t.Args.optional(),
      title: t.Label.optional(),
      /** The row's label field (shown and announced) and its order field (an int; `sort_order` when absent). */
      fields: z.object({ label: z.string(), order: z.string().optional() }).strict(),
      /** Writes one row's new order: an update command of the list's entity. Pruned with its command. */
      edit: z.object({ command: t.CommandRef }).strict().optional(),
      /** The id of a row to highlight (a binding), such as the row just created. */
      highlight: t.BindingRef.optional(),
    })
    .strict();
}
