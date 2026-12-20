// `weekly-grid@1` (back-office block B4): weekly time windows of one list (rows with a day, a start and an end in
// minutes after local midnight) drawn as a days x times grid; picking empty cells adds a window through a create
// command, picking a window removes it through a row command. Generic: the field names, the days (the day field's
// closed list) and the commands are config. One time zone: windows are wall times as stored.
// Prototype against the planned F0-a layout: shared types are passed in until the schema split lands.
import { z } from 'zod';

export const WEEKLY_GRID_STEPS = [15, 30, 60] as const;

export function weeklyGridProps(t: { Label: z.ZodTypeAny; QueryRef: z.ZodTypeAny; CommandRef: z.ZodTypeAny; Args: z.ZodTypeAny }) {
  return z
    .object({
      /** A records list whose rows are windows. */
      query: t.QueryRef,
      args: t.Args.optional(),
      title: t.Label.optional(),
      /** G-PCA-15: the note shown while the list's parent is not set yet (a pack string, e.g. "this tutor has no
       *  account yet"), in place of the generic text naming the field. `{field}` names the missing field. */
      unbound: t.Label.optional(),
      /** The row's day (a field with a closed list of days), start and end (int minutes after local midnight). */
      fields: z.object({ day: z.string(), start: z.string(), end: z.string() }).strict(),
      /** The days shown, in order (values of the day field); all its options when absent. */
      days: z.array(z.string()).min(1).max(7).optional(),
      /** The hours shown (default 8 to 20). */
      hours: z
        .object({ from: z.number().int().min(0).max(23), to: z.number().int().min(1).max(24) })
        .strict()
        .refine((h) => h.from < h.to, 'hours.from before hours.to')
        .optional(),
      /** Minutes per cell (default 30). */
      step: z.union(WEEKLY_GRID_STEPS.map((s) => z.literal(s)) as [z.ZodLiteral<15>, z.ZodLiteral<30>, z.ZodLiteral<60>]).optional(),
      /** Adds a window: the create command, and the fixed values it sends with day/start/end (bindings; `today` is
       *  the reader's date, `params.*` the page's). Pruned with its command. */
      create: z.object({ command: t.CommandRef, values: t.Args.optional() }).strict().optional(),
      /** Removes a window: a row command run on the row (e.g. archive). Pruned with its command. */
      remove: z.object({ command: t.CommandRef }).strict().optional(),
    })
    .strict();
}
