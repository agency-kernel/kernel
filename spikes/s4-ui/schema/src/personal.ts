// k-dashboard-personal: a dashboard each person arranges. A `grid` that declares `personal` lets the person reorder its
// tiles, resize them and hide the ones the page names `hideable`; `standard` is the layout a role starts from. What the
// person arranges is one of their preferences (`dashboard.<route>.<grid>`, kept with them on every device), and it can
// only order, size or hide the tiles the compiled document holds: a tile the reader may not see is never brought back.
import { z } from 'zod';
import type { SizeClass } from './common.ts';
import { NodeId } from './common.ts';

/** A tile's sizes, each a declared span per size class. */
export const TILE_SIZES = ['small', 'medium', 'large'] as const;
export type TileSize = (typeof TILE_SIZES)[number];
/** The span of each size at each size class (12 columns): a phone shows two small tiles a row, a wide screen four. */
export const TILE_SPANS: Record<TileSize, Record<SizeClass, number>> = {
  small: { compact: 6, medium: 6, expanded: 4, large: 3, xlarge: 3 },
  medium: { compact: 12, medium: 12, expanded: 6, large: 6, xlarge: 6 },
  large: { compact: 12, medium: 12, expanded: 12, large: 12, xlarge: 12 },
};
/** Most tiles of a personal grid: what a person arranges stays short (and within `prefs.max_bytes`). */
export const PERSONAL_TILES_MAX = 24;

const RoleName = z.string().regex(/^[a-z][a-z0-9_]*$/, 'role: lower snake case');
const StandardTile = z.object({ id: NodeId, size: z.enum(TILE_SIZES).optional() }).strict();

export const Personal = z
  .object({
    /** The tiles a person may hide; the others always show. */
    hideable: z.array(NodeId).max(PERSONAL_TILES_MAX).optional(),
    /** The layout a role starts from: the tiles in order, each with a size; a tile left out starts hidden (so it must
     *  be hideable). A reader with several roles takes the first role here they hold; without one, the page's order. */
    standard: z.record(RoleName, z.array(StandardTile).max(PERSONAL_TILES_MAX)).optional(),
  })
  .strict();
export type PersonalConfig = z.infer<typeof Personal>;

/** The compiled form: the hideable tiles the reader sees, the spans of the sizes at the document's size class, and the
 *  standard for the reader's roles over the tiles they see (null: the page's order and sizes). */
export type DocPersonal = { hideable: string[]; spans: Record<TileSize, number>; standard: { id: string; size?: TileSize }[] | null };
