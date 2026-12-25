// `import@1` (back-office block B5): bring rows in from an Excel or CSV file. The template's header is the
// export's (the fields' labels, in order), with a drop-down per closed list in Excel; the file is parsed in the browser, each row becomes one item of a bulk create job
// (`/v1/bulk/{entity}/create`), and the job's per-item results come back per row. Prototype against the planned D18
// contract: shared types are passed in until the F0-a split lands.
import { z } from 'zod';

/** Most rows one import sends when the server's meta does not say (`import.max_rows`). */
export const IMPORT_MAX_ROWS = 50;
/** Most a page may name; the server's own limit applies either way. */
export const IMPORT_MOST_ROWS = 5000;

export function importProps(t: { Label: z.ZodTypeAny; CommandRef: z.ZodTypeAny; Args: z.ZodTypeAny; QueryRef: z.ZodTypeAny; Map: (v: z.ZodTypeAny) => z.ZodTypeAny }) {
  return z
    .object({
      /** The create command (`<entity>.create`): pruned with it, so a reader who may not create gets no import. */
      command: t.CommandRef,
      /** The template's columns: fields of the entity's create, in order (the export's headers are their labels).
       *  The agency's own columns (`import.columns` of the entity's meta), when it set some, replace them. */
      fields: z.array(z.string().regex(/^[a-z][a-z0-9_]*$/)).min(1).max(30),
      /** Fixed values sent with every row (bindings, e.g. the page's site). A multi-select field (a list of options)
       *  may take a list of its options instead (G-PCA-14, as records forms since G-PCA-1: `modes: [in_person]`). */
      values: t.Map(z.union([z.string(), z.array(z.string().max(100)).max(50)])).optional(),
      /** Reference fields a cell names by the referenced record's label or code instead of its id (G-PCA-4: a pupils
       * file naming each pupil's school): the cell is looked up among the rows of `query` (a list of the referenced
       * entity, read under the reader's own view, so a file can name only records the reader may read), matched on
       * `label` (default `name`) or `code`, case and surrounding spaces ignored, and sent as its `value` (default
       * `id`). A cell naming no record, or more than one, is reported at its row, and the row is not sent. */
      refs: z
        .record(
          z.string().regex(/^[a-z][a-z0-9_]*$/),
          z.object({ query: t.QueryRef, value: z.string().optional(), label: z.string().optional(), code: z.string().optional() }).strict(),
        )
        .optional(),
      title: t.Label.optional(),
      max_rows: z.number().int().min(1).max(IMPORT_MOST_ROWS).optional(),
    })
    .strict();
}
