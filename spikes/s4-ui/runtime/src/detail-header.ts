// G-PCA-13: a records detail's header under its title, as the mock detail draws it: the `subtitle` fields' values
// joined with " · " (empty ones left out, so no "a ·  · b"), each in the format a list draws that field in.
import { cardFieldFormat, type EntityMeta } from './records.ts';
import type { Row } from './api.ts';
import { getPath } from './core.ts';

/** The subtitle line of a detail, or null when none of its fields has a value. `text` gives a field's display text
 *  (option and state labels, the platform's own) in the format it is passed. */
export function detailSubtitle(fields: readonly string[] | undefined, row: Row, meta: EntityMeta | null, text: (field: string, v: unknown, format: string | undefined) => string): string | null {
  const parts: string[] = [];
  for (const f of fields ?? []) {
    const v = getPath(row, f);
    if (v === undefined || v === null || v === '' || (Array.isArray(v) && v.length === 0)) continue;
    parts.push(text(f, v, cardFieldFormat(f, undefined, meta)));
  }
  return parts.length ? parts.join(' · ') : null;
}
