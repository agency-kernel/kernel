// Tones: the meaning a pill, badge or tile carries. Each tone names one colour token (`var(--<token>)` on the web,
// the theme value on native); a value is never a CSS class. Which value gets which tone is config (a value -> tone
// map on the column or badge), never code.
import { TONE_NAMES, type ToneName } from './names.ts';

/** The colour token of each tone. The category tones fall back to the default text colour until the token tiers
 * declare `color.category.*`. */
export const TONE_TOKENS: Readonly<Record<ToneName, { token: string; fallback?: string }>> = {
  success: { token: 'color.status.success' },
  warning: { token: 'color.status.warning' },
  danger: { token: 'color.status.danger' },
  info: { token: 'color.status.info' },
  neutral: { token: 'color.text.muted' },
  brand: { token: 'color.brand.primary' },
  ...(Object.fromEntries(
    TONE_NAMES.filter((t) => t.startsWith('category.')).map((t) => [t, { token: `color.${t}`, fallback: 'color.text.default' }]),
  ) as Record<`category.${1 | 2 | 3 | 4 | 5 | 6 | 7 | 8}`, { token: string; fallback: string }>),
};

/** A tone name, or `neutral` for anything else (an unknown tone renders as plain, never as an error). */
export function toneOf(name: unknown): ToneName {
  return typeof name === 'string' && Object.hasOwn(TONE_TOKENS, name) ? (name as ToneName) : 'neutral';
}

/** The tone a value gets from a value -> tone map (own keys only); `neutral` when the map has none for it. */
export function toneFor(map: unknown, value: unknown): ToneName {
  if (!map || typeof map !== 'object' || Array.isArray(map) || value === null || value === undefined) return 'neutral';
  const key = String(value);
  return Object.hasOwn(map, key) ? toneOf((map as Record<string, unknown>)[key]) : 'neutral';
}

/** The CSS colour of a tone: always a `var(--token)`, with the fallback token where the tone has one. */
export function toneCssVar(tone: ToneName): string {
  const t = TONE_TOKENS[tone] ?? TONE_TOKENS.neutral;
  const v = (k: string) => `--${k.replace(/\./g, '-')}`;
  return t.fallback ? `var(${v(t.token)}, var(${v(t.fallback)}))` : `var(${v(t.token)})`;
}

/** The theme value of a tone (native reads raw values): the token, else its fallback, else undefined. */
export function toneValue(tone: ToneName, theme: Record<string, string | undefined>): string | undefined {
  const t = TONE_TOKENS[tone] ?? TONE_TOKENS.neutral;
  return theme[t.token] ?? (t.fallback ? theme[t.fallback] : undefined);
}
