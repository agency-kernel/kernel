import { z } from 'zod';
import { Args, essential, Label, map, role } from '../common.ts';
import { BindingRef, CallRef, QueryRef, RouteRef } from '../refs.ts';

/** A form posting to a declared module route (`call`): one field per declared input it lays out (`inputs`, in order;
 * all when absent), the path's placeholders filled from `args`, each refusal at its input or above the form. */
export const RouteFormProps = z
  .object({
    call: CallRef,
    args: Args.optional(),
    title: Label.optional(),
    inputs: z.array(z.string().regex(/^[a-z][a-z0-9_]*$/)).max(20).optional(),
    on_success: z.object({ route: RouteRef, args: Args.optional() }).strict().optional(),
    /** Where each `ref` or `list` input picks from: a query, the column sent and the column shown. A source Cedar refuses is
     * removed with its query (the input then offers nothing). */
    sources: role(z.record(z.string().regex(/^[a-z][a-z0-9_]*$/), z.object({ query: QueryRef, value: z.string(), label: z.string() }).strict()), 'map').optional(),
    /** Where a visible conflict links to (`conflict.id` and the like in `args`). */
    conflict_link: z.object({ route: RouteRef, args: Args.optional() }).strict().optional(),
  })
  .strict();

/** `route-form@2` (G56): `values`, inputs the form sends fixed with every preview and write and never lays out, so the
 * form cannot change them (a chooser option's kind of session, its meeting type): `params.<name>` (a parameter the
 * page declares) or a quoted literal. Every key is an input of the call, none laid out by `inputs`; a binding the
 * principal may not read denies the form. No downgrade: a client without it would post without the fixed values, so it
 * gets the update notice. */
export const RouteForm2Props = RouteFormProps.extend({
  values: essential(map(BindingRef).optional()),
  /** G-PCW-12: what an input the form lays out starts with (a new session opened on a day and a time of the calendar):
   *  the same bindings as `values`, but shown and freely changed. Not for an input picked from a list of records, whose
   *  choice an address cannot show by name. A value the input could not hold is left out, and a binding the principal
   *  may not read leaves the input empty: a start is a help, never a condition of the form. */
  start_values: map(BindingRef).optional(),
}).strict();

/** `route-form@3` (kmob #147): `consent`, an input the person agrees to and never types. A required tick names the
 * agreement (`label`, `{version}` in it) and links its text (`url`); the input is sent with `version` only once ticked.
 * With no version or no address the form says it is not open yet (`unpublished`) and posts nothing: a consent is never sent
 * to a text the person cannot read. No downgrade: a client without it would post no consent, or one never shown. */
export const RouteFormConsent = z
  .object({ input: z.string().regex(/^[a-z][a-z0-9_]*$/), version: BindingRef, url: BindingRef, label: Label, unpublished: Label })
  .strict();
export const RouteForm3Props = RouteForm2Props.extend({ consent: essential(RouteFormConsent) }).strict();
