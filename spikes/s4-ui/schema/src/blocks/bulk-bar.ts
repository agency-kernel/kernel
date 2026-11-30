// `bulk-bar@1` (back-office block B3): the commands a table's selected rows can take at once. It reads the target
// table's selection from page state (`selection:<table>`, set by the table's selection column) and sends one bulk
// job per action (`/v1/bulk/{entity}/{command}`, items `{ id }`); the server judges each item as the single command
// would. Each action is pruned with its command; a bar with none left, or whose table is not sent, is not sent.
// Prototype against the planned F0-a layout: shared types are passed in until the split lands.
import { z } from 'zod';

/** Most rows one bulk action sends. */
export const BULK_MAX_ITEMS = 200;
export const selectionKey = (table: string) => `selection:${table}`;

export function bulkBarProps(t: { Label: z.ZodTypeAny; NodeId: z.ZodTypeAny; CommandRef: z.ZodTypeAny }) {
  return z
    .object({
      targets: z.array(t.NodeId).length(1),
      /** Each a blueprint command of the table's entity, run on every selected row. */
      actions: z
        .array(z.object({ command: t.CommandRef, label: t.Label.optional(), confirm: t.Label.optional(), danger: z.boolean().optional() }).strict())
        .min(1)
        .max(6),
    })
    .strict();
}
