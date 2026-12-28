// The theme page's model: the agency's palette mixed from its main and second colours, the colours a theme draws, the
// compiled theme and its contrast results. Resolution, the pairs and the publish gate are the compiler's own (`@s4/compiler` tokens.ts,
// imported, never copied): the gate is `validateTheme`'s contrast codes, so the page blocks exactly what publish refuses.
import { compileTheme, contrast, contrastPairs, themePairs, tokenDefs, validateTheme } from '@s4/compiler/src/tokens.ts';
import { CLASSIC, layersOf, lookOf, type LookBrand } from '@s4/compiler/src/look.ts';
import core from '../../fixtures/core/tokens.core.tokens.json';
import resolver from '../../fixtures/core/tokens.resolver.json';

/** A theme layer as the theme files hold it: token name → value, and per-scheme values. */
export type Layer = { set?: Record<string, unknown>; schemes?: Record<string, Record<string, unknown>>; look?: string; brand?: LookBrand };
/** `GET /v1/config/theme` (crates/server/src/config_theme.rs): the pack's theme, the colours an agency may set
 *  (`colours`), and the agency's own over it (`overlay`: the setting `brand.palette`). */
export type ThemeConfig = { version: number; pack: Layer & { id: string; sizes?: Record<string, unknown> }; colours: string[]; overlay: Palette };
/** The setting the agency's colours are saved in, through the settings draft and publish (#274). */
export const PALETTE_KEY = 'brand.palette';
export type Palette = { set?: Record<string, string>; schemes?: Record<string, Record<string, string>> };

/** Every scheme the resolver declares (publish checks each), light and dark first. */
const ORDER = ['light', 'dark'];
const rank = (s: string) => (ORDER.includes(s) ? ORDER.indexOf(s) : ORDER.length);
export const SCHEMES: string[] = Object.keys((resolver as any).modifiers.scheme).sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
export const DENSITY = 'comfortable';
/** The body-text minimum publish checks against (resolver constraints). */
export const MIN_CONTRAST: number = (resolver as any).constraints.min_contrast.text;

/** Whether the theme's look reads token values as they are set: only the classic one does (compiler look.ts); kept for
 *  the compiler's look tests (test/unit/look.test.ts). */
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
 *  component tokens read it there. */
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

/** The pack's look as it draws, before any colour of the agency's (bop): a look of its own puts its values in the
 *  pack's place, so the agency's palette is laid over those, never over the pack's file. */
export const drawnPack = (pack: Layer): Layer => layersOf(resolver, {}, pack).pack;

const isTone = (v: unknown) => !!v && typeof v === 'object' && '$tone' in (v as object);
const look = (resolver as any).looks.modern as { set: Record<string, unknown> };

/** The colours this page sets: the tones the look mixes from the agency's two colours that the server takes. The
 *  server takes reference colours only (`colours`, crates/manifest/src/theme.rs `Palette::tokens`), all in `set`. */
export const mixedTones = (colours: readonly string[]) => Object.entries(look.set).filter(([k, v]) => isTone(v) && colours.includes(k)).map(([k]) => k);

/**
 * The palette for an agency's main colour and, if it gives one, its second: the shades K-DS's look mixes from them
 * (`layersOf`, the modern look's `$tone` values), each moved until it reads on its grounds, laid over the agency's
 * palette as it is (`base`). Only those shades are replaced, in `set` and in every scheme: any other colour the agency
 * has stays. The rest of the look (sizes, fonts, its greys) is not the agency's.
 */
export function paletteOf(color: string, second: string | null, colours: readonly string[], base: Palette = {}): Palette {
  const mixed = layersOf(resolver, { look: 'modern', brand: { color, ...(second ? { second } : {}) } }).pack;
  const tones = mixedTones(colours);
  const rest = (vals: Record<string, string> = {}) => Object.fromEntries(Object.entries(vals).filter(([k]) => !tones.includes(k)));
  const set = { ...rest(base.set), ...Object.fromEntries(tones.map((k) => [k, mixed.set[k] as string])) };
  const schemes = Object.fromEntries(Object.entries(base.schemes ?? {}).map(([s, vals]) => [s, rest(vals)]).filter(([, vals]) => Object.keys(vals).length));
  return Object.keys(schemes).length ? { set, schemes } : { set };
}

/** The main and second colours a theme draws in light: the agency's, else the pack's (the classic look's two). */
export function brandOf(pack: Layer, palette: Palette): { color: string | null; second: string | null } {
  const of = (token: string) => swatch(drawnPack(pack), palette, 'light', token).hex;
  return { color: of('color.brand.primary'), second: of('color.brand.secondary') };
}
