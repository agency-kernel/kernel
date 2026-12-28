// A form's variants (ADR 011 `applies_when`, ADR 033 decision 13): the groups and fields of one form shown only to
// some roles or on one platform, so a pack writes one form instead of a copy per audience. Presentation only: the
// server never reads it and hiding a field here protects nothing (who may read or write a field is Cedar's, what a
// field needs is a form rule). Only what a screen knows before it is sent can be named: the reader's roles and their
// platform. What depends on the record or on a value typed (its kind, status, mode, the programme chosen) is a
// form rule's condition, checked by the server; any other key is refused here.
import { z } from 'zod';

const Role = z.string().regex(/^[a-z][a-z0-9_]*$/);
export const FormTargets = z
  .object({
    /** One role, or several that the reader must all hold. */
    audience: z.union([Role, z.array(Role).min(1).max(20)]).optional(),
    platform: z.enum(['web', 'mobile']).optional(),
  })
  .strict()
  .refine((t) => t.audience !== undefined || t.platform !== undefined, 'applies_when names no target');
export type FormTargets = z.infer<typeof FormTargets>;

export const audienceOf = (t: FormTargets | undefined): string[] => (t?.audience === undefined ? [] : [t.audience].flat());

/** What a screen is compiled for. */
export type FormReader = { roles: readonly string[]; platform: 'web' | 'mobile' };
export const platformOf = (client: string): FormReader['platform'] => (client === 'web' ? 'web' : 'mobile');

/** Every condition holds (ADR 011): each role listed is held, and the platform is the reader's. */
export const targetsHold = (t: FormTargets | undefined, r: FormReader): boolean =>
  audienceOf(t).every((a) => r.roles.includes(a)) && (t?.platform === undefined || t.platform === r.platform);

type Field = string | { field: string; applies_when?: FormTargets; required_if?: { field: string } };
type Group = { fields: Field[]; applies_when?: FormTargets };
const nameOf = (f: Field) => (typeof f === 'string' ? f : f.field);

/** The layout one reader gets: the groups and fields whose targets hold (a field's and its group's both), without the
 *  targets themselves; a group left without a field goes, and so does the `required_if` hint of a field whose other
 *  field is not in this variant. A field laid out more than once is asked once, where it comes first: a person may
 *  hold the roles of two variants. `null`: every field, as if no target were written. */
export function layoutFor<G extends Group>(layout: G[], r: FormReader | null): G[] {
  const holds = (t: FormTargets | undefined) => r === null || targetsHold(t, r);
  const seen = new Set<string>();
  const first = (f: Field) => !seen.has(nameOf(f)) && !!seen.add(nameOf(f));
  const groups = layout
    .filter((g) => holds(g.applies_when))
    .map(({ applies_when: _, ...g }) => ({ ...g, fields: g.fields.filter((f) => (typeof f === 'string' || holds(f.applies_when)) && first(f)) }))
    .filter((g) => g.fields.length > 0);
  const laid = new Set(groups.flatMap((g) => g.fields.map(nameOf)));
  const plain = (f: Field): Field => {
    if (typeof f === 'string') return f;
    const { applies_when: _, required_if, ...rest } = f;
    return required_if && laid.has(required_if.field) ? { ...rest, required_if } : rest;
  };
  return groups.map((g) => ({ ...g, fields: g.fields.map(plain) })) as unknown as G[];
}

/** A form's props for one reader: their layout, and no prefilled value of a field that is laid out for others only. A
 *  form sends a value it does not lay out, so it would be sent by someone who never sees it. */
export function variantFor<P extends { layout: Group[]; values?: Record<string, unknown> }>(props: P, r: FormReader | null): P {
  const layout = layoutFor(props.layout, r);
  if (!props.values) return { ...props, layout };
  const names = (l: Group[]) => new Set(l.flatMap((g) => g.fields.map(nameOf)));
  const [written, mine] = [names(props.layout), names(layout)];
  return { ...props, layout, values: Object.fromEntries(Object.entries(props.values).filter(([k]) => !written.has(k) || mine.has(k))) };
}
