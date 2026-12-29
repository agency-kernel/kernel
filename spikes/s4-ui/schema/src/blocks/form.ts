import { z } from 'zod';
import { Args, BlockRef, Cel, essential, IconName, Label, map, NodeId, PerClass } from '../common.ts';
import { FormTargets } from '../targets.ts';
import { BindingRef, CommandRef, QueryRef, RouteRef } from '../refs.ts';

/** What was typed and is not in the list may be added to it: `field` is the target's text field the words go in. The
 *  part is dropped for a principal who may not run `command`, a create of the target. */
const PickerCreate = z.object({ command: CommandRef, field: z.string().regex(/^[a-z][a-z0-9_]*$/) }).strict();

export const FormField = z.union([
  z.string(),
  z
    .object({
      field: z.string(),
      label: Label.optional(),
      /** G-PCW-9: one sentence under the field, read out with it (what to write, why it is asked). */
      help: Label.optional(),
      widget: z.string().optional(),
      show_if: Cel.optional(),
      /** Who gets the field: roles the reader holds, or a platform (ADR 011). Presentation only: hiding a field
       *  protects nothing, the server never reads this. Refused where a role that may send the form would lack a field
       *  it needs. With the group's own `applies_when`, both must hold. */
      applies_when: FormTargets.optional(),
      requires: z.object({ client: z.array(BlockRef) }).strict().optional(),
      fallback: z.object({ widget: z.string(), label: Label.optional() }).strict().optional(),
      /** The generic ref-picker: a reference field is chosen by searching its target entity through `query` (a
       *  records list of the target, so the search runs under the caller's view of it) and shown by the target's
       *  display. Required for every `ref` field of a records form; checked against the blueprints. Essential: a
       *  field whose picker the principal may not search is not sent (never a ref field with no way to choose).
       *  A people picker (G16): on a uuid person field with no ref, `query` is a directory query and `send` the
       *  person's link field the form sends (`actor_id`), which the query returns and never leaves empty.
       *  `distinct_in_repeat` (one form per row of a repeat, e.g. a first and a second choice): leaves out what the
       *  same field holds in the other rows, saved or typed. It only offers less: the pack's unique index refuses a
       *  record chosen twice. One reference of a records list: not with `multiple` or `send`, nor with `create`,
       *  which would offer a choice of another row as a new entry. */
      picker: essential(z.object({ query: QueryRef, placeholder: Label.optional(), send: z.string().regex(/^[a-z][a-z0-9_]*$/).optional(), multiple: z.boolean().optional(), create: PickerCreate.optional(), distinct_in_repeat: z.literal(true).optional() }).strict().refine((x) => !(x.distinct_in_repeat && (x.multiple || x.send || x.create)), { message: 'distinct_in_repeat is for one reference of a records list, with nothing added to it' }).optional()),
      /** form@2 (G66): the field is required while another field of the form holds `equals` (a detail when the
       *  reason is "other"). A display hint only: the form marks it required, and the server refuses the write
       *  (an input's `required_when`), so the form is never the only check. `field` is laid out in the same form. */
      required_if: z.object({ field: z.string().regex(/^[a-z][a-z0-9_]*$/), equals: z.union([z.string(), z.number(), z.boolean()]) }).strict().optional(),
      /** G-UIK-1: how many of its group's columns the field takes (1-4, never more than the group has): a long text
       *  across a row. */
      span: z.number().int().min(1).max(4).optional(),
    })
    .strict(),
]);

const Group = {
  group: Label.optional(),
  columns: PerClass(z.number().int().min(1).max(4)).optional(),
  /** G-UIK-1: `card` draws the group as a section card: a registry icon in a tile, the group name as an overline (the
   *  label transform), a `description` under it; `plain` (default) a heading only. */
  variant: z.enum(['plain', 'card']).optional(),
  icon: IconName.optional(),
  description: Label.optional(),
};

const fieldName = (f: z.infer<typeof FormField>) => (typeof f === 'string' ? f : f.field);
export const FormProps = z
  .object({
    entity: z.string(),
    mode: z.enum(['create', 'edit', 'filter']),
    title: Label.optional(),
    /** Inside a repeat (one form per row, each saved by its own write): the row's field that names the form, in place
     *  of `title`. Required there and refused elsewhere. */
    item_title: z.string().regex(/^[a-z][a-z0-9_]*$/).optional(),
    command: CommandRef.optional(),
    args: Args.optional(),
    targets: z.array(NodeId).optional(),
    layout: z
      .array(
        z
          .object({
            ...Group,
            /** Who gets the group, as on a field: presentation only, it protects nothing. */
            applies_when: FormTargets.optional(),
            fields: z.array(FormField).min(1),
          })
          .strict(),
      )
      .min(1),
    /** Records forms: the fields the tenant added to the entity (ADR 038) that the reader reads, in a group after the
     *  form's own. Which they are is the server's answer when the form opens; without any, no group. */
    own_fields: z.object(Group).strict().optional(),
    autosave: z.enum(['draft', 'off']).optional(),
    submit_label: Label.optional(),
    /** G-PCL-19: where the submit button sits. `inline` (default) after the last field; `pinned` at the foot of the
     *  drawer the form is in, the fields scrolling above it (a long form's submit stays in reach). Outside a drawer a
     *  pinned form draws as an inline one. */
    submit_bar: z.enum(['inline', 'pinned']).optional(),
    /** Edit mode: the record to load (a query + args); validation rules come from the entity metadata. Essential: a
     *  principal who may not read the record gets no form (never an edit form that submits blind). */
    record: essential(z.object({ query: QueryRef, args: Args.optional() }).strict().optional()),
    /** Edit mode: the loaded record's field naming its IANA zone; timestamp inputs are wall times in that zone. */
    zone_field: z.string().optional(),
    on_success: z.object({ route: RouteRef, args: Args.optional() }).strict().optional(),
    /** Records forms (G26): values from the route or the record, by field name: `params.<name>` (a parameter the page
     *  declares), `row.<field>` (a field of the form's record) or a quoted literal, as the renderer reads it. A field
     *  the form lays out starts with its value and stays editable; any other is fixed and sent with every preview and
     *  write. Every key is a field the form's command writes, every value a binding the walk decides: one the
     *  principal may not read denies the form. Inside a repeat, `item.<field>` is a field of the row (checked by the validator and the compiler). A multi-select field (a list
     *  of options) may take a list of its options instead (G-PCA-1: `modes: [in_person]`), fixed or as its start. */
    values: essential(map(z.union([BindingRef, z.array(z.string().max(100)).max(50)])).optional()),
  })
  .strict()
  .superRefine((p, ctx) => {
    // `required_if` names another field laid out in the same form (the one whose value it reads).
    const laid = new Set(p.layout.flatMap((g) => g.fields.map(fieldName)));
    for (const f of p.layout.flatMap((g) => g.fields))
      if (typeof f === 'object' && f.required_if && (f.required_if.field === f.field || !laid.has(f.required_if.field)))
        ctx.addIssue({ code: 'custom', path: ['layout'], message: `required_if of ${f.field}: ${f.required_if.field} is not another field of this form` });
  });
