import { z } from 'zod';
import { FormatName, Label, map, role } from '../common.ts';
import { Binding } from './binding.ts';

const DetailField = z.union([z.string(), z.object({ field: z.string(), label: Label.optional(), format: FormatName.optional() }).strict()]);
export const DetailProps = z
  .object({
    ...Binding,
    variant: z.enum(['header', 'sections']).optional(),
    title: z.string().optional(),
    /** k-person-picture: a file field holding the record's picture (a person's), drawn before the title. Without one,
     *  while it loads, or when its read is refused, the title's initials instead. */
    picture: z.string().optional(),
    subtitle: z.array(z.string()).optional(),
    badges: z.array(z.object({ field: z.string(), tone_map: map(role(z.enum(['success', 'warning', 'danger', 'neutral']), 'tone')) }).strict()).optional(),
    /** `collapsed` (Phase 1): the section folds behind its heading, folded at first (`true`) or shown (`false`);
     * absent: not foldable. */
    sections: z.array(z.object({ label: Label, fields: z.array(DetailField), collapsed: z.boolean().optional() }).strict()).optional(),
    /** The fields the tenant added to the entity (ADR 038) that the reader reads on this record, in a section after
     *  the others; without any, no section. */
    own_fields: z.object({ label: Label, collapsed: z.boolean().optional() }).strict().optional(),
    labels: map(z.string()).optional(),
    /** Records API: the record's field naming its IANA zone; its times show as wall times there (else the reader's). */
    zone_field: z.string().optional(),
  })
  .strict();
