// The UI registries' names (docs: UI conception 5.4, closed vocabularies): the icons, tones and formats a pack may
// name. The compiler refuses a name outside these lists; a renderer that meets one anyway (an older client, a
// hand-edited document) renders plain text or nothing, never an error. Adding a name is a kernel change (tier 2)
// with a catalogue example. The renderers, SVG paths and tone tokens behind each name live beside this file.

/** Icon names: drawn from a Lucide subset (ISC licence, notice kept with the paths). The first thirteen are the names
 * the packs and fixtures already use. */
export const ICON_NAMES = [
  'route', 'home-heart', 'calendar', 'chart', 'user', 'users', 'help', 'layers', 'receipt', 'door', 'chat',
  'settings', 'plus',
  'home', 'search', 'filter', 'bell', 'mail', 'phone', 'map-pin', 'clock', 'check', 'x',
  'chevron-left', 'chevron-right', 'chevron-up', 'chevron-down', 'arrow-left', 'arrow-right', 'menu',
  'more-horizontal', 'pencil', 'trash', 'download', 'upload', 'eye', 'eye-off', 'lock', 'log-out', 'info',
  'alert-triangle', 'file-text', 'building', 'briefcase', 'graduation-cap', 'book-open', 'star',
] as const satisfies readonly string[];

/** Tone names: the meaning a pill or badge carries; each maps to colour tokens, never to a value-named class. */
export const TONE_NAMES = [
  'success', 'warning', 'danger', 'info', 'neutral', 'brand',
  'category.1', 'category.2', 'category.3', 'category.4', 'category.5', 'category.6', 'category.7', 'category.8',
] as const satisfies readonly string[];

/** Format names: how a cell or value is shown. These are the formats the renderers handle today. */
export const FORMAT_NAMES = [
  'badge', 'check', 'currency', 'date', 'datetime', 'datetime-short', 'email', 'hours', 'integer', 'percent', 'time',
] as const satisfies readonly string[];

export type IconName = (typeof ICON_NAMES)[number];
export type ToneName = (typeof TONE_NAMES)[number];
export type FormatName = (typeof FORMAT_NAMES)[number];
export type RegistryKind = 'icon' | 'tone' | 'format';

const KNOWN: Record<RegistryKind, ReadonlySet<string>> = {
  icon: new Set(ICON_NAMES),
  tone: new Set(TONE_NAMES),
  format: new Set(FORMAT_NAMES),
};

/** Whether `name` is in the `kind` registry. An unknown kind is never known. */
export function isKnown(kind: RegistryKind, name: string): boolean {
  return Object.hasOwn(KNOWN, kind) && KNOWN[kind].has(name);
}
