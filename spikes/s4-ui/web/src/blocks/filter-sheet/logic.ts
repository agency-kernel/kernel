// G-RESP-3: when a filter panel is a sheet. `auto` (the default) is a sheet below 768 px and the inline panel from
// there up; `inline` and `sheet` hold at every width.
export type Presentation = 'auto' | 'inline' | 'sheet';

/** The widest viewport (px) that still gets the sheet under `auto`. */
export const SHEET_BELOW = 768;

/** Whether the panel shows as a sheet behind a button, for its presentation and the viewport width. */
export function asSheet(presentation: Presentation | undefined, width: number): boolean {
  if (presentation === 'sheet') return true;
  if (presentation === 'inline') return false;
  return width < SHEET_BELOW;
}

/** The number of terms in a page filter (the JSON a filter bar or panel writes): the terms of its top-level `and` or
 *  `or`, else one for a single term; none for no filter or one that does not parse. */
export function filterTerms(json: string | null | undefined): number {
  if (!json) return 0;
  try {
    const f = JSON.parse(json);
    if (!f || typeof f !== 'object') return 0;
    if (Array.isArray(f.and)) return f.and.length;
    if (Array.isArray(f.or)) return f.or.length;
    return 1;
  } catch {
    return 0;
  }
}
