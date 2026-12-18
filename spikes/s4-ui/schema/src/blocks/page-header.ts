// `page-header@1` (Phase 1, UI conception 5.4): a page's title, an optional subtitle and icon, and the page's main
// actions on the right. The actions are the node's own `actions`, so they are pruned like every other action (a
// principal sees only the commands and routes they may use). A record's header is `detail@1`'s header variant; the
// one binding here fills the title's placeholders (G40: "Hello, {first_name}" from the person's own record).
import { z } from 'zod';
import { IconName, Label, map } from '../common.ts';
import { Binding } from './binding.ts';

export const PageHeaderProps = z
  .object({
    title: Label,
    subtitle: Label.optional(),
    /** An icon registry name (runtime/src/registry); an unknown name draws nothing. */
    icon: IconName.optional(),
    /** G40: where the title's `{name}` placeholders are read: one row (a page data entry or a query, e.g. the person's
     *  own record with `self: 'true'`) and, for each placeholder, the field that fills it (`first_name: first_name`).
     *  An object of its own so that a principal who may not read it loses this binding alone, never the header. */
    title_from: z.object({ ...Binding, params: map(z.string().max(64)) }).strict().optional(),
    /** G40: the title while the row is on its way, refused, missing a value, or its binding was pruned (required with
     *  `title_from`). */
    title_fallback: Label.optional(),
  })
  .strict();
