// `import@1` (back-office block B5): bring rows in from a CSV file. The template is the export's header row (the
// fields' labels, in order); the file is parsed in the browser, each row becomes one item of a bulk create job
// (`/v1/bulk/{entity}/create`), and the job's per-item results come back per row. Prototype against the planned D18
// contract: shared types are passed in until the F0-a split lands.
import { z } from 'zod';

/** Most rows one import sends (the demo's honest minimum is 50). */
export const IMPORT_MAX_ROWS = 50;

export function importProps(t: { Label: z.ZodTypeAny; CommandRef: z.ZodTypeAny; Args: z.ZodTypeAny }) {
  return z
    .object({
      /** The create command (`<entity>.create`): pruned with it, so a reader who may not create gets no import. */
      command: t.CommandRef,
      /** The template's columns: fields of the entity's create, in order (the export's headers are their labels). */
      fields: z.array(z.string().regex(/^[a-z][a-z0-9_]*$/)).min(1).max(30),
      /** Fixed values sent with every row (bindings, e.g. the page's site). */
      values: t.Args.optional(),
      title: t.Label.optional(),
      max_rows: z.number().int().min(1).max(IMPORT_MAX_ROWS).optional(),
    })
    .strict();
}
