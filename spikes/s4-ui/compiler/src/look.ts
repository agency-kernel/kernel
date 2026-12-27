// The look of a theme (ds-foundations). `classic` is the look as it was: core defaults, the pack's values, the agency's.
// `modern` is a complete look of its own (`looks.modern` in tokens.resolver.json): the agency gives its colour, its logo
// and, if it wants, a second colour and a font (`brand`; when neither names a colour there, those of the classic values
// stay); every other value a pack or an agency sets stays in its file
// for the classic look and is not read. The tones the look mixes from the agency's colour are computed here, once, so
// web, native and console get the same plain values (React Native has no `color-mix`).
import { contrast } from './contrast.ts';

export type LookBrand = { color?: string; second?: string; font?: string };
export const CLASSIC = 'classic';

/** The look a theme chooses: the agency's word, else its theme pack's, else classic. */
export function lookOf(overlay: any, pack?: any): string {
  return overlay?.look ?? pack?.look ?? CLASSIC;
}

type Lab = [number, number, number];
const HEX = /^#[0-9a-f]{6}$/i;
const srgb = (hex: string): Lab => {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((c) => (c / 255 <= 0.04045 ? c / 255 / 12.92 : ((c / 255 + 0.055) / 1.055) ** 2.4)) as Lab;
};
const lab = (hex: string): Lab => {
  const [r, g, b] = srgb(hex);
  const [l, m, s] = [0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b, 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b, 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b].map(Math.cbrt);
  return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s];
};
const hexOf = ([L, a, b]: Lab): string => {
  const [l, m, s] = [L + 0.3963377774 * a + 0.2158037573 * b, L - 0.1055613458 * a - 0.0638541728 * b, L - 0.0894841775 * a - 1.291485548 * b].map((x) => x ** 3);
  const rgb = [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s];
  return `#${rgb.map((c) => Math.round(255 * Math.min(1, Math.max(0, c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055))).toString(16).padStart(2, '0')).join('')}`;
};
/** `part` percent of `a` in `b`, as CSS `color-mix(in oklab, a part%, b)`. */
export function mix(a: string, part: number, b: string): string {
  const [x, y] = [lab(a), lab(b)];
  return hexOf(x.map((v, i) => (v * part + y[i] * (100 - part)) / 100) as Lab);
}

/**
 * A value a look computes: `part` percent of the agency's colour (`of`: its first or its second one) in `with`. With
 * `on` (colours, or tokens of the same look and scheme) it is then moved towards `with`, 2% at a time, until it is
 * readable on each of them: an agency's colour is adjusted, never refused.
 */
export type Tone = { $tone: { of: 'color' | 'second'; part: number; with: string; on?: string[] } };
const isTone = (v: unknown): v is Tone => !!v && typeof v === 'object' && '$tone' in v;

function computed(vals: Record<string, unknown>, all: Record<string, unknown>, brand: Required<Omit<LookBrand, 'font'>>, min: number): Record<string, unknown> {
  const tone = (v: Tone): string => {
    const { of, part, with: ground, on = [] } = v.$tone;
    const grounds = on.map((g) => (HEX.test(g) ? g : isTone(all[g]) ? tone(all[g] as Tone) : String(all[g])));
    for (let p = part; p > 0; p -= 2) {
      const c = mix(brand[of], p, ground);
      if (grounds.every((g) => contrast(c, g) >= min)) return c;
    }
    return ground;
  };
  return Object.fromEntries(Object.entries(vals).map(([k, v]) => [k, isTone(v) ? tone(v) : v]));
}

/** Where the classic look takes its two brand colours from: the system token, and the palette's it stands for (tokens.core.tokens.json). */
export const CLASSIC_BRAND = { color: ['color.brand.primary', 'ref.color.primary.600'], second: ['color.brand.secondary', 'ref.color.secondary.700'] } as const;
/**
 * The brand colours a theme's classic values draw in light: what a look starts from when neither pack nor agency names a
 * colour for it. A colour set on the palette counts, and so does one named by another token; a colour neither the pack
 * nor the agency sets is none of theirs.
 */
function classicBrand(pack: any, overlay: any): LookBrand {
  const own: Record<string, any> = { ...pack?.set, ...pack?.schemes?.light, ...overlay?.set, ...overlay?.schemes?.light };
  const drawn = ([token, palette]: readonly [string, string]): string | undefined => {
    let v = own[token] ?? `{${palette}}`;
    for (let hops = 0; hops < 64 && typeof v === 'string' && v.startsWith('{'); hops++) v = own[v.slice(1, -1)];
    const hex = String(v?.hex ?? v).replace(/^#(.)(.)(.)$/, '#$1$1$2$2$3$3');
    return HEX.test(hex) ? hex : undefined;
  };
  return Object.fromEntries(Object.entries(CLASSIC_BRAND).flatMap(([k, names]) => (drawn(names) ? [[k, drawn(names)]] : [])));
}

/**
 * The layers a theme is resolved from: as given in the classic look; in another, the look's own values in the pack's
 * place, with the agency's colours mixed in, and nothing else of the pack or the agency. The
 * classic look has no entry in the resolver; the theme schema refuses any other name.
 */
export function layersOf(resolver: any, overlay: any, pack?: any): { overlay: any; pack: any } {
  const look = resolver.looks?.[lookOf(overlay, pack)];
  if (!look) return { overlay, pack };
  const given: LookBrand = { ...pack?.brand, ...overlay?.brand };
  const own: LookBrand = given.color ? given : { ...classicBrand(pack, overlay), ...given };
  const color = own.color && HEX.test(own.color) ? own.color : look.brand.color;
  const brand = { color, second: own.second && HEX.test(own.second) ? own.second : color };
  const min = resolver.constraints.min_contrast.text;
  const schemes = Object.fromEntries(Object.entries<any>(look.schemes ?? {}).map(([s, vals]) => [s, computed(vals, { ...look.set, ...vals }, brand, min)]));
  const set = { ...computed(look.set, look.set, brand, min), ...(own.font ? { 'font.family.body': [own.font, ...look.set['font.family.body']] } : {}) };
  return { overlay: { defaults: overlay?.defaults, assets: overlay?.assets }, pack: { set, schemes, sizes: look.sizes ?? {} } };
}

/** The font files a look ships (`fixtures/core/fonts/`), each with its licence, which travels with every copy: none in the classic look. An agency's own font stands before
 *  the look's, which stays: it draws when the agency's file is missing, and a browser reads only the one it needs. */
export function fontsOf(resolver: any, overlay: any, pack?: any): { family: string; src: string; weight?: string; licence: string }[] {
  return resolver.looks?.[lookOf(overlay, pack)]?.fonts ?? [];
}
