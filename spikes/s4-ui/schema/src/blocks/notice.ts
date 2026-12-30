import { z } from 'zod';
import { FormatName, Label, map, role } from '../common.ts';
import { Binding } from './binding.ts';

const Tone = role(z.enum(['info', 'warning']), 'tone');
export const NoticeProps = z.object({ label: Label, tone: Tone.optional(), reason: z.object({ code: z.string(), params: map(z.string()) }).optional() }).strict();

/** The furthest a banner's end may lie from its time field: a week, in minutes. */
export const NOTICE_MINUTES_MAX = 10080;
const At = z.object({ field: z.string(), minutes: z.number().int().min(-NOTICE_MINUTES_MAX).max(NOTICE_MINUTES_MAX).optional() }).strict();
/** `notice@2` (fx-scr-banner): a banner bound to a field and a time of one record. Every condition given holds, or
 *  nothing is drawn; it comes and goes by itself at the minute, by the server's clock. A field the reader may not see
 *  is no reason to say anything: then no banner. The compiler asks for one condition at least. */
export const Notice2Props = z
  .object({
    ...Binding,
    /** Its text; `{field}` is the record's value and `{left}` the time until `until` ("25 minutes"). */
    label: Label,
    /** How a value in the text is written, by field (as a detail's `format`). */
    formats: map(FormatName).optional(),
    tone: Tone.optional(),
    /** The field holds one of these values. */
    when: z.object({ field: z.string(), is: z.array(z.union([z.string(), z.boolean(), z.number()])).min(1).max(20) }).strict().optional(),
    /** From this time of the record on, plus or minus minutes. */
    from: At.optional(),
    /** Until this one: at it, the banner is gone. */
    until: At.optional(),
  })
  .strict();
