import { z } from 'zod';
import { Args, essential, FormatName, Label, map, ToneName } from '../common.ts';
import { BindingRef, QueryRef } from '../refs.ts';

/** Most records side by side: past it the columns are too narrow to read. */
export const COMPARE_MAX = 6;

const CompareField = z.union([z.string(), z.object({ field: z.string(), label: Label.optional(), format: FormatName.optional(), tone_map: map(ToneName).optional() }).strict()]);

/** `compare@1` (G-PCL-22): a list's records side by side, one column each in the list's order (an assessment per
 *  moment of the year), and one row per field, so a change reads across. The list runs under the reader's view. */
export const CompareProps = z
  .object({
    /** Its own list, asked for the records it draws: never a page data entry, whose rows it could not limit. */
    query: QueryRef,
    args: Args.optional(),
    /** Narrows the list to the page's record, as a table's (G81). Essential: a reader who may not read the record gets
     *  no block. */
    filter_from: essential(map(BindingRef).optional()),
    title: Label.optional(),
    /** The fields that name each record, in its column's head: the moment, and under it, a date. */
    heading: CompareField,
    subheading: CompareField.optional(),
    sections: z.array(z.object({ label: Label.optional(), fields: z.array(CompareField).min(1).max(40) }).strict()).min(1).max(12),
    /** The first records of the list shown (default 4); a note says how many are left out. */
    max: z.number().int().min(2).max(COMPARE_MAX).optional(),
    empty: z.object({ label: Label }).strict().optional(),
  })
  .strict();
