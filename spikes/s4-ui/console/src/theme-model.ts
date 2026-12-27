// The theme page's model: which reference token each palette swatch edits in a scheme, the compiled theme and its
// contrast results. Resolution, the pairs and the publish gate are the compiler's own (`@s4/compiler` tokens.ts,
// imported, never copied): the gate is `validateTheme`'s contrast codes, so the page blocks exactly what publish refuses.
import { compileTheme, contrast, contrastPairs, themePairs, tokenDefs, validateTheme } from '@s4/compiler/src/tokens.ts';
import { CLASSIC, layersOf, lookOf, type LookBrand } from '@s4/compiler/src/look.ts';
import core from '../../fixtures/core/tokens.core.tokens.json';
import resolver from '../../fixtures/core/tokens.resolver.json';

/** A theme layer as the theme files hold it: token name → value, and per-scheme values. */
export type Layer = { set?: Record<string, unknown>; schemes?: Record<string, Record<string, unknown>>; look?: string; brand?: LookBrand };
/** `GET /v1/config/theme` (fixtures/README.md): the pack's theme and the tenant's overlay. */
export type ThemeConfig = { version: number; pack: Layer & { id: string; version: string }; overlay: Layer };

/** Every scheme the resolver declares (publish checks each), light and dark first. */
const ORDER = ['light', 'dark'];
const rank = (s: string) => (ORDER.includes(s) ? ORDER.indexOf(s) : ORDER.length);
export const SCHEMES: string[] = Object.keys((resolver as any).modifiers.scheme).sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
export const DENSITY = 'comfortable';
/** The body-text minimum publish checks against (resolver constraints). */
export const MIN_CONTRAST: number = (resolver as any).constraints.min_contrast.text;

/** The swatches of the palette: the system token each shows (what renderers read), by label key. */
export const SWATCHES = [
  { token: 'color.brand.primary', label: 'theme.swatch.primary' },
  { token: 'color.brand.onPrimary', label: 'theme.swatch.on_primary' },
  { token: 'color.brand.secondary', label: 'theme.swatch.secondary' },
  { token: 'color.surface.base', label: 'theme.swatch.background' },
  { token: 'color.text.default', label: 'theme.swatch.text' },
] as const;

/** Whether the theme's look reads the token values this page edits: only the classic one does (compiler look.ts). */
export const readsValues = (pack: Layer, overlay: Layer): boolean => lookOf(overlay, pack) === CLASSIC;

const defs = tokenDefs(core);
const alias = (v: unknown) => (typeof v === 'string' && /^\{[^}]+\}$/.test(v) ? v.slice(1, -1) : null);

/** Token values in `scheme` before aliases are followed, in the compiler's layer order (no size class here). */
function layered(pack: Layer, overlay: Layer, scheme: string): Record<string, unknown> {
  ({ overlay, pack } = layersOf(resolver, overlay, pack));
  const raw: Record<string, unknown> = Object.fromEntries(Object.entries(defs).map(([k, d]) => [k, d.$value]));
  for (const l of [pack.set, (resolver as any).modifiers.scheme[scheme], pack.schemes?.[scheme], overlay.set, overlay.schemes?.[scheme]])
    for (const [k, v] of Object.entries(l ?? {})) if (k in raw) raw[k] = v;
  return raw;
}

/** A colour value as `#rrggbb` (a DTCG colour object or a hex string), or null. */
export function hexOf(v: unknown): string | null {
  const h = typeof v === 'string' ? v : v && typeof v === 'object' ? (v as { hex?: unknown }).hex : null;
  return typeof h === 'string' && /^#[0-9a-f]{6}$/i.test(h) ? h.toLowerCase() : null;
}

/** The reference token behind `token` in `scheme` (the end of its alias chain), its colour, and how many system and
 *  component tokens read it there. Editing the swatch sets that reference token, as a pack does. */
export function swatch(pack: Layer, overlay: Layer, scheme: string, token: string) {
  const raw = layered(pack, overlay, scheme);
  const end = (k: string) => {
    for (let n = k, hops = 0; hops < 64; hops++) {
      const next = alias(raw[n]);
      if (!next) return n;
      n = next;
    }
    return k;
  };
  const ref = end(token);
  const readers = Object.keys(raw).filter((k) => !k.startsWith('ref.') && end(k) === ref).length;
  return { ref, hex: hexOf(raw[ref]), readers };
}

export type Check = { fg: string; bg: string; ratio: number; ok: boolean };

/** The compiled theme of `scheme` (CSS values) and every pair publish checks in it (a clear ground is checked on
 *  each surface it shows through to, as the compiler does). */
export function compile(pack: Layer, overlay: Layer, scheme: string) {
  const css = compileTheme(core, resolver, overlay, scheme, DENSITY, pack);
  const checks: Check[] = themePairs(css, contrastPairs(core)).map(([fg, bg]) => {
    const ratio = contrast(css[fg], css[bg]);
    return { fg, bg, ratio, ok: ratio >= MIN_CONTRAST };
  });
  checks.sort((x, y) => Number(x.ok) - Number(y.ok) || x.ratio - y.ratio);
  return { css, checks };
}

/** The schemes publish refuses for low contrast: the compiler's own check (every scheme, every size class). */
export function failingSchemes(pack: Layer, overlay: Layer): string[] {
  const low = validateTheme(core, resolver, overlay, pack).filter((e) => e.code === 'ui.theme.contrast_low');
  return SCHEMES.filter((s) => low.some((e) => e.params?.scheme === s));
}
