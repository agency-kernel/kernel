// `chooser@1` (back-office block B6): "what do you want to create?" — a short list of options, each a label, an
// optional description, icon and tone, and the one ref it leads to (a route, a command, or a call's form route).
// The ref sits on the option itself, so the generic access walk removes a denied option whole; a chooser left with
// no option is not sent. Prototype against the planned F0-a layout: shared types are passed in until the split.
import { z } from 'zod';

export const CHOOSER_MAX_OPTIONS = 12;

export function chooserProps(t: { Label: z.ZodTypeAny; NodeId: z.ZodTypeAny; RouteRef: z.ZodTypeAny; CommandRef: z.ZodTypeAny; CallRef: z.ZodTypeAny; Args: z.ZodTypeAny }) {
  const common = {
    id: t.NodeId,
    label: t.Label,
    description: t.Label.optional(),
    /** A name from the icon registry; an unknown name draws nothing. */
    icon: z.string().meta({ role: 'icon' }).optional(),
    /** A name from the tone registry (colours the icon); unknown is neutral. */
    tone: z.string().meta({ role: 'tone' }).optional(),
  };
  const Option = z.union([
    z.object({ ...common, route: t.RouteRef, args: t.Args.optional() }).strict(),
    z.object({ ...common, command: t.CommandRef, args: t.Args.optional() }).strict(),
    /** A module call: its form opens on `route` (the call and the form route are both checked). */
    z.object({ ...common, call: t.CallRef, route: t.RouteRef, args: t.Args.optional() }).strict(),
  ]);
  return z
    .object({
      title: t.Label.optional(),
      intro: t.Label.optional(),
      options: z.array(Option).min(1).max(CHOOSER_MAX_OPTIONS),
      /** Most options side by side on a wide screen (1–4); one column on phones whatever this says. */
      columns: z.number().int().min(1).max(4).optional(),
    })
    .strict();
}
