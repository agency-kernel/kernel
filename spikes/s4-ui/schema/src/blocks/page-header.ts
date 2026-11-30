// `page-header@1` (Phase 1, UI conception 5.4): a page's title, an optional subtitle and icon, and the page's main
// actions on the right. The actions are the node's own `actions`, so they are pruned like every other action (a
// principal sees only the commands and routes they may use). No data binding: a record's header is `detail@1`'s
// header variant.
import { z } from 'zod';

export function pageHeaderProps(t: { Label: z.ZodTypeAny }) {
  return z
    .object({
      title: t.Label,
      subtitle: t.Label.optional(),
      /** An icon registry name (runtime/src/registry); an unknown name draws nothing. */
      icon: z.string().optional(),
    })
    .strict();
}
