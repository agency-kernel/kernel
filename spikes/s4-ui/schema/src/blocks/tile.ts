import { z } from 'zod';
import { Cel, IconName, Label, role, ToneName } from '../common.ts';
import { RouteAction } from '../actions.ts';
import { Binding } from './binding.ts';

export const TileProps = z
  .object({
    ...Binding,
    label: Label,
    /** In a `repeat`, take the label from the item instead. */
    label_field: z.string().optional(),
    value: z.string(),
    format: role(z.enum(['integer', 'hours', 'duration', 'currency', 'percent']), 'format').optional(),
    threshold: z.object({ warn: Cel.optional(), danger: Cel.optional() }).strict().optional(),
    route: RouteAction.optional(),
    /** Tiles (Phase 1): an icon registry name, a tone registry name for the tile's accent (a threshold that holds
     * wins), and a muted caption under the label. */
    icon: IconName.optional(),
    tone: ToneName.optional(),
    caption: Label.optional(),
    /** G-PCW-11: figures the caption quotes, each a field of the tile's query: `{status__active} active` takes the
     *  one it names, written as the tile's value is (`format`); a share's two counts, `part` and `whole`, are plain
     *  numbers. The caption shows once they are read. */
    caption_values: z.array(z.string()).min(1).max(6).optional(),
    /** A short explanation of the value (G20): a tooltip on hover and keyboard focus, and the tile's accessible
     * description (`aria-describedby`), not only a `title`. */
    hint: Label.optional(),
    /** f-stats-period: under a `timeframe@1` on a calendar span, also count the period before and show the change
     *  (an arrow and a percentage; none when the period before counted nothing, or for all time). */
    compare: z.literal('previous').optional(),
  })
  .strict();
