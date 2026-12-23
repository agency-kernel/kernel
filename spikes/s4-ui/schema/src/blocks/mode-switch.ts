// `mode-switch@1` (Phase 1, UI conception 5.2): switches the page between modes that are explicit routes (a list or a
// calendar, in person or remote), never a hidden condition on the same document. Each option is a route the
// principal must be allowed to open: the compiler's deny-by-default prop walk drops an option whose route is not, and
// a switch left with fewer than two options draws nothing.
import { z } from 'zod';
import { IconName, NodeId } from '../common.ts';

export function modeSwitchProps(t: { Label: z.ZodTypeAny; RouteRef: z.ZodTypeAny; Args: z.ZodTypeAny }) {
  const Option = z
    .object({
      label: t.Label,
      route: t.RouteRef,
      args: t.Args.optional(),
      /** An icon registry name; an unknown name draws nothing. */
      icon: IconName.optional(),
      /** G-PCC-PW11: the mode's id, which a navigation item names in its `contexts` to belong to this mode. */
      id: NodeId.optional(),
    })
    .strict();
  return z
    .object({
      /** The switch's accessible name (what the modes are about). */
      label: t.Label,
      options: z.array(Option).min(2).max(5),
    })
    .strict();
}
