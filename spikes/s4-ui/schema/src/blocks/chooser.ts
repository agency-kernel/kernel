// `chooser@1` (back-office block B6): "what do you want to create?" — a short list of options, each a label, an
// optional description, icon and tone, and the one ref it leads to (a route, a command, or a call's form route).
// The ref sits on the option itself, so the generic access walk removes a denied option whole; a chooser left with
// no option is not sent.
import { z } from 'zod';
import { IconName, ToneName } from '../common.ts';

export const CHOOSER_MAX_OPTIONS = 12;

export function chooserProps(t: { Label: z.ZodTypeAny; NodeId: z.ZodTypeAny; RouteRef: z.ZodTypeAny; CommandRef: z.ZodTypeAny; CallRef: z.ZodTypeAny; Args: z.ZodTypeAny }) {
  const common = {
    id: t.NodeId,
    label: t.Label,
    description: t.Label.optional(),
    /** A name from the icon registry; an unknown name draws nothing. */
    icon: IconName.optional(),
    /** A name from the tone registry (colours the icon); unknown is neutral. */
    tone: ToneName.optional(),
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
