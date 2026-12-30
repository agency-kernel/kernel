// The registry name lists (see index.ts). Kept apart so the registry's own modules import them without a cycle.

/** Icon names: drawn from a Lucide subset (ISC licence, notice kept with the paths). The first thirteen are the names
 * the packs and fixtures already use; `gear` is an alias of `settings`. */
export const ICON_NAMES = [
  'route', 'home-heart', 'calendar', 'chart', 'user', 'users', 'help', 'layers', 'receipt', 'door', 'chat',
  'settings', 'plus',
  'home', 'search', 'filter', 'bell', 'mail', 'phone', 'map-pin', 'clock', 'check', 'x',
  'chevron-left', 'chevron-right', 'chevron-up', 'chevron-down', 'arrow-left', 'arrow-right', 'menu',
  'more-horizontal', 'pencil', 'trash', 'download', 'upload', 'eye', 'eye-off', 'lock', 'log-out', 'info',
  'alert-triangle', 'file-text', 'building', 'briefcase', 'graduation-cap', 'book-open', 'star',
  'gear', 'user-check', 'id-card', 'video', 'hierarchy', 'plane', 'shield', 'trophy', 'moon', 'sun', 'school',
  'monitor', 'archive', 'handshake', 'link', 'tag', 'clipboard',
  'user-plus', 'user-x', 'user-minus', 'user-search', 'user-cog', 'shield-check', 'gauge', 'trending-up',
  // G-PCA-18: gender pills (`icon_map` male: mars, female: venus)
  'mars', 'venus',
  // k-list-refresh: a header's "read again" button
  'refresh',
] as const satisfies readonly string[];

/** Tone names: the meaning a pill or badge carries; each maps to colour tokens, never to a value-named class. */
export const TONE_NAMES = [
  'success', 'warning', 'danger', 'info', 'neutral', 'brand',
  'category.1', 'category.2', 'category.3', 'category.4', 'category.5', 'category.6', 'category.7', 'category.8',
] as const satisfies readonly string[];

/** Format names: how a cell or value is shown (one entry each in formats.ts). `badge` is the older name of `pill`. */
export const FORMAT_NAMES = [
  'text', 'number', 'integer', 'count', 'ratio', 'percent', 'progress', 'hours', 'duration', 'currency',
  'date', 'datetime', 'datetime-short', 'time', 'when', 'date-numeric', 'datetime-numeric',
  'pill', 'badge', 'check', 'person', 'contact', 'email', 'phone', 'rank', 'minutes', 'steps', 'money_cents', 'hundredths',
  'labels', 'range', 'date_range', 'datetime_span', 'counter', 'avatar',
] as const satisfies readonly string[];

export type IconName = (typeof ICON_NAMES)[number];
export type ToneName = (typeof TONE_NAMES)[number];
export type FormatName = (typeof FORMAT_NAMES)[number];
export type RegistryKind = 'icon' | 'tone' | 'format';
