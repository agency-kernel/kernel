// Icon sets: the registry's names drawn in one of several styles. `default` is the registry's own shapes (Lucide,
// icons.ts); `outline` is the outline style of common mobile vector icon sets (Ionicons
// outline, icon-outline.ts). A tenant theme picks one with `icons.set`. The names stay the registry's (a closed
// vocabulary the validator checks): a set only redraws them, and a name a set lacks falls back to the default
// shape, never to nothing. A set name the build does not know is the default set.
import { ICON_SHAPES, iconShape } from './icons.ts';
import { OUTLINE_SHAPES } from './icon-outline.ts';

/** One SVG element of a set's icon: its tag and attributes (React names). */
export type SetNode = readonly ['path' | 'circle' | 'rect' | 'line' | 'polyline' | 'polygon' | 'ellipse', Readonly<Record<string, string>>];
/** A set: its drawing box, the attributes of the `<svg>` root, and its shapes by registry name. */
export type IconSet = { viewBox: string; root: Readonly<Record<string, string | number>>; shapes: Readonly<Record<string, readonly SetNode[]>> };

export const DEFAULT_ICON_SET = 'default';
/** The theme key naming the set (a tenant theme value; absent: the default set). */
export const ICON_SET_KEY = 'icons.set';

export const ICON_SETS: Readonly<Record<string, IconSet>> = {
  // stroke drawing in a 24 x 24 box, 2 px round strokes in currentColor (what every icon drew before sets)
  default: { viewBox: '0 0 24 24', root: { fill: 'none', stroke: 'currentColor', strokeWidth: 2, strokeLinecap: 'round', strokeLinejoin: 'round' }, shapes: ICON_SHAPES },
  // a 512 x 512 box; each element brings its own fill and stroke, the root fills with currentColor
  outline: { viewBox: '0 0 512 512', root: { fill: 'currentColor', stroke: 'none' }, shapes: { ...OUTLINE_SHAPES, gear: OUTLINE_SHAPES.settings } },
};
export const ICON_SET_NAMES: readonly string[] = Object.keys(ICON_SETS);

/** The set a theme value names: a known set, else the default. */
export const iconSetOf = (v: unknown): string => (typeof v === 'string' && Object.hasOwn(ICON_SETS, v) ? v : DEFAULT_ICON_SET);

/** How to draw a registry name in a set: the set it is drawn from (the asked one, or the default when that set
 * lacks the name), its box and root attributes, and its shape. Null for a name outside the registry, in every set. */
export function resolveIcon(name: unknown, set?: unknown): { set: string; def: IconSet; shape: readonly SetNode[] } | null {
  if (typeof name !== 'string' || !iconShape(name)) return null;
  const s = iconSetOf(set);
  const def = ICON_SETS[s];
  if (s !== DEFAULT_ICON_SET && Object.hasOwn(def.shapes, name)) return { set: s, def, shape: def.shapes[name] };
  return { set: DEFAULT_ICON_SET, def: ICON_SETS[DEFAULT_ICON_SET], shape: iconShape(name)! };
}
