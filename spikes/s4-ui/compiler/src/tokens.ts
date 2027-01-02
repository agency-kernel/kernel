// DTCG tokens → flat resolved map per (brand overlay, scheme, density). Web turns it into CSS variables,
// native into a theme object; one source for both (ADR 012 point 5).
import { SIZE_CLASSES, type ReasonCode } from '@s4/schema';
import { contrast } from './contrast.ts';
import { layersOf } from './look.ts';
import { ICON_SET_KEY, ICON_SET_NAMES, TONE_NAMES, TONE_TOKENS } from '@s4/runtime';

export { contrast };

type Flat = Record<string, unknown>;

function flatten(tree: any, prefix = '', out: Record<string, { $type: string; $value: unknown }> = {}) {
  for (const [k, v] of Object.entries(tree)) {
    if (k.startsWith('$')) continue;
    const name = prefix ? `${prefix}.${k}` : k;
    if (v && typeof v === 'object' && '$value' in (v as any)) out[name] = v as any;
    else if (v && typeof v === 'object') flatten(v, name, out);
  }
  return out;
}

/** A DTCG colour object as CSS: its hex, or `rgb(r g b / a)` when it has an alpha below 1 (`transparent` at 0). */
function colorCss(v: any): string {
  const a = v.alpha ?? 1;
  if (a >= 1) return v.hex;
  if (a <= 0) return 'transparent';
  const n = parseInt(String(v.hex).slice(1), 16);
  return `rgb(${(n >> 16) & 255} ${(n >> 8) & 255} ${n & 255} / ${a})`;
}

/** A DTCG dimension as a CSS length (`0` for zero, as a shadow writes it). */
const lengthCss = (d: any, bareZero = false): string => (bareZero && d.value === 0 ? '0' : `${d.value}${d.unit}`);

function toCss(type: string, v: unknown): string {
  if (typeof v === 'string') return v;
  if (type === 'color' && v && typeof v === 'object') return colorCss(v);
  if ((type === 'dimension' || type === 'duration') && v && typeof v === 'object') return lengthCss(v);
  if (type === 'fontFamily' && Array.isArray(v)) return v.map((f) => (/\s/.test(f) ? `"${f}"` : f)).join(', ');
  if (type === 'shadow' && v && typeof v === 'object') {
    const one = (s: any) =>
      [s.inset ? 'inset' : '', lengthCss(s.offsetX, true), lengthCss(s.offsetY, true), lengthCss(s.blur, true), s.spread && s.spread.value !== 0 ? lengthCss(s.spread) : '', colorCss(s.color)].filter(Boolean).join(' ');
    return (Array.isArray(v) ? v : [v]).map(one).join(', ');
  }
  return String(v);
}

export function tokenNames(core: any): string[] {
  return Object.keys(flatten(core));
}

/** The token that places a tile's icon, and the placements the renderers draw (`start`: in the flow, as before). */
export const TILE_ICON_PLACEMENT_KEY = 'tile.icon.placement';
export const TILE_ICON_PLACEMENTS: readonly string[] = ['start', 'top-end'];
/** The token names that carry a placement: the tile's own and the system token it aliases. */
export const ICON_PLACEMENT_KEYS: readonly string[] = [TILE_ICON_PLACEMENT_KEY, 'icons.placement'];
/**
 * Tokens that pick one of a few named choices, and the choices the renderers draw: a value none knows would silently
 * draw the default, so validateTheme refuses it (`ui.theme.unknown_choice`).
 */
export const CHOICE_TOKENS: Readonly<Record<string, readonly string[]>> = {
  /** G-PCL-9: a tile's label under its value (`after`, as before) or above it (`before`); the system token it aliases. */
  'tile.label.placement': ['after', 'before'],
  'figure.label.placement': ['after', 'before'],
  /** G-PCL-8: a menu group label's case; the system token it aliases. */
  'nav.group.transform': ['uppercase', 'none', 'capitalize', 'lowercase'],
  'font.overline.transform': ['uppercase', 'none', 'capitalize', 'lowercase'],
  /** ds-nav: the shell's controls in the bar over the page, as before, or in the side menu. */
  'layout.controls': ['bar', 'side'],
  /** ds-lists: how a list is drawn (runtime/src/list-look.ts). */
  'list.actions': ['inline', 'menu'],
  'list.frame': ['flow', 'fixed'],
};

export type Tier = 'reference' | 'system' | 'component';

/**
 * The tier of a token name (UI conception 4.2): `reference` (the raw palette, `ref.*`: literal values a pack or tenant
 * may change, never read by a renderer), `component` (a block part, aliasing system tokens) or `system` (everything
 * else: what renderers read; colours alias the reference palette, per scheme). The resolver lists the groups.
 */
export function tierOf(name: string, resolver: any): Tier {
  const group = name.split('.')[0];
  if ((resolver.tiers?.reference ?? []).includes(group)) return 'reference';
  if ((resolver.tiers?.component ?? []).includes(group)) return 'component';
  return 'system';
}

/** The declared type and raw (unresolved) value of every core token. */
export function tokenDefs(core: any): Record<string, { $type: string; $value: unknown }> {
  return flatten(core);
}

/** A resolved token: its declared DTCG type and its value with every alias followed (a DTCG value, or a literal string). */
export type ResolvedToken = { $type: string; $value: unknown };

/**
 * Layers per (scheme, density): core defaults, pack base, the core scheme layer, the pack's own values for that
 * scheme (on top: a pack lists only what differs from the core mapping), the agency overlay, the agency's own values
 * for that scheme (`schemes.<scheme>`), then density. With a size class (G-THEME-28), the pack's `sizes.<size>` follows
 * the pack's scheme values and the agency's follows the agency's. Only
 * known names are written. Reference tokens resolve the others and are not part of the result: renderers read
 * system and component tokens only. Another look than the classic one gives its own layers (`layersOf`). The values stay typed (DTCG), so each renderer converts them itself: the web
 * to CSS (`compileTheme`), native to React Native values (`native/src/theme`).
 */
export function resolveTokens(core: any, resolver: any, overlay: any, scheme: string, density: string, pack?: any, size?: string): Record<string, ResolvedToken> {
  ({ overlay, pack } = layersOf(resolver, overlay, pack));
  const defs = flatten(core);
  const raw: Flat = Object.fromEntries(Object.entries(defs).map(([k, d]) => [k, d.$value]));
  const layer = (vals: Record<string, unknown> | undefined) => {
    for (const [k, v] of Object.entries(vals ?? {})) if (k in raw) raw[k] = v;
  };
  // A size class's values, then its values for this scheme (G-THEME-31: `sizes.<size>.schemes.<scheme>`).
  const sized = (vals: any) => {
    layer(vals);
    layer(sizeSchemes(vals)[scheme]);
  };
  layer(pack?.set);
  layer(resolver.modifiers.scheme[scheme]);
  layer(pack?.schemes?.[scheme]);
  if (size) sized(pack?.sizes?.[size]);
  layer(overlay?.set);
  layer(overlay?.schemes?.[scheme]);
  if (size) sized(overlay?.sizes?.[size]);
  const dens = resolver.modifiers.density[density] ?? {};
  // `out` holds each token's resolved value, then (below) the typed token itself.
  const out: Record<string, any> = {};
  const alias = (v: unknown) => (typeof v === 'string' && /^\{[^}]+\}$/.test(v) ? v.slice(1, -1) : null);
  const resolve = (k: string, seen = new Set<string>()): unknown => {
    const ref = alias(raw[k]);
    if (ref) {
      if (seen.has(ref)) throw new Error(`token cycle at ${ref}`);
      return resolve(ref, new Set([...seen, ref]));
    }
    return raw[k];
  };
  for (const k of Object.keys(raw)) if (tierOf(k, resolver) !== 'reference') out[k] = resolve(k);
  const base: Flat = { ...out };
  for (const [k, v] of Object.entries(base)) out[k] = { $type: defs[k]?.$type ?? 'string', $value: v } satisfies ResolvedToken;
  for (const [group, factor] of Object.entries(dens.$scale ?? {})) {
    for (const [k, t] of Object.entries(out)) {
      if (k.startsWith(`${group}.`)) out[k] = { $type: t.$type, $value: { value: Math.round(parseFloat(toCss(t.$type, t.$value)) * (factor as number)), unit: 'px' } };
    }
  }
  for (const [k, v] of Object.entries(dens)) if (!k.startsWith('$') && k in out) out[k] = { $type: out[k].$type, $value: v };
  // An alias follows density: a token naming one that density changed (`field.height` -> `control.height.md`) takes
  // the density value of the first link in its chain that changed, as if the renderer read that token itself.
  const moved = (k: string) => toCss(out[k].$type, out[k].$value) !== toCss(defs[k]?.$type ?? 'string', base[k]);
  const changed = new Set(Object.keys(out).filter((k) => k in dens || moved(k)));
  for (const k of Object.keys(out)) {
    if (changed.has(k)) continue;
    for (let link = alias(raw[k]), hops = 0; link && hops < 64; link = alias(raw[link]), hops++) {
      if (changed.has(link)) {
        out[k] = out[link];
        break;
      }
    }
  }
  return out as Record<string, ResolvedToken>;
}

/** The resolved tokens of one (scheme, density) as CSS values, plus the target sizes and the mode names. */
export function compileTheme(core: any, resolver: any, overlay: any, scheme: string, density: string, pack?: any, size?: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [k, t] of Object.entries(resolveTokens(core, resolver, overlay, scheme, density, pack, size))) out[k] = toCss(t.$type, t.$value);
  out['target.min.pointer'] = `${resolver.constraints.min_target_px.pointer}px`;
  out['target.min.touch'] = `${resolver.constraints.min_target_px.touch}px`;
  // the body size floors (G-THEME-12): native draws body text at least at the touch one, whatever the size class
  out['font.min.pointer'] = `${resolver.constraints.min_font_px.pointer}px`;
  out['font.min.touch'] = `${resolver.constraints.min_font_px.touch}px`;
  out['mode.scheme'] = scheme;
  out['mode.density'] = density;
  if (size) out['mode.size'] = size;
  return out;
}

/** The surfaces a pill, badge or tile's toned text sits on. */
const TONE_GROUNDS = ['color.surface.base', 'color.surface.raised', 'pill.background'];
const dedupe = (pairs: [string, string][]) => pairs.filter(([fg, bg], i) => pairs.findIndex(([f, b]) => f === fg && b === bg) === i);

/**
 * The text/background pairs every compiled theme must keep readable (WCAG AA for body text): what each colour token
 * declares in `$extensions["org.s4.contrast"]` (the token set, not a hard-coded list), and each tone's colour on every
 * surface a pill sits on.
 */
export function contrastPairs(core: any): [string, string][] {
  const declared = Object.entries(flatten(core)).flatMap(([fg, d]: [string, any]) => ((d.$extensions?.['org.s4.contrast'] ?? []) as string[]).map((bg): [string, string] => [fg, bg]));
  return dedupe([...declared, ...TONE_NAMES.flatMap((t) => TONE_GROUNDS.map((bg): [string, string] => [TONE_TOKENS[t].token, bg]))]);
}

/** The surfaces a part with a clear (transparent) background shows through to: its text is checked on each of them. */
export const CLEAR_GROUNDS = ['color.surface.base', 'color.surface.raised', 'panel.background'];
/** True for a fully transparent colour value. */
export function isClear(v: string | undefined): boolean {
  return typeof v === 'string' && (v.trim() === 'transparent' || /^rgba?\([^)]*[,/]\s*0(\.0+)?\s*\)$/.test(v.trim()));
}

/** The per-scheme values inside one size class's values (G-THEME-31): `schemes` is the one key there that is not a
 *  token name. */
export const SIZE_SCHEMES_KEY = 'schemes';
export function sizeSchemes(vals: any): Record<string, Record<string, unknown>> {
  const s = vals?.[SIZE_SCHEMES_KEY];
  return s && typeof s === 'object' && !Array.isArray(s) ? s : {};
}
/** A size class's own token values, without its per-scheme ones. */
function sizeTokens(vals: any): Record<string, unknown> {
  return Object.fromEntries(Object.entries<unknown>(vals ?? {}).filter(([k]) => k !== SIZE_SCHEMES_KEY));
}

/** The size classes a theme sets values for (the pack's and the agency's), in size order: each has its own theme file. */
export function sizesOf(overlay: any, pack?: any): string[] {
  const names = new Set([...Object.keys(pack?.sizes ?? {}), ...Object.keys(overlay?.sizes ?? {})]);
  return SIZE_CLASSES.filter((n) => names.has(n));
}

/**
 * The pairs to check in one compiled theme: a pair whose background is clear (a tab or menu group drawn with no fill,
 * the default) is checked on every surface it can show through to instead, so a transparent ground never hides a
 * pair and never fails as an unreadable colour.
 */
export function themePairs(theme: Record<string, string>, pairs: [string, string][]): [string, string][] {
  // a ground that is itself clear (a panel with no tint) shows the surface under it: check the others
  const solid = CLEAR_GROUNDS.filter((g) => !isClear(theme[g]));
  const grounds = solid.length > 0 ? solid : CLEAR_GROUNDS;
  return dedupe(pairs.flatMap(([fg, bg]): [string, string][] => (isClear(theme[bg]) ? grounds.map((g): [string, string] => [fg, g]) : [[fg, bg]])));
}

/** The input class of a size class (G-THEME-12): `touch` or `pointer`, from the resolver; an unlisted size is touch. */
export function inputOf(resolver: any, size: string): 'touch' | 'pointer' {
  return resolver.constraints.input?.[size] === 'pointer' ? 'pointer' : 'touch';
}

export function validateTheme(core: any, resolver: any, overlay: any, pack?: any): ReasonCode[] {
  const errs: ReasonCode[] = [];
  const names = new Set(tokenNames(core));
  const unknown = (vals: Record<string, unknown> | undefined, source: string) => {
    for (const k of Object.keys(vals ?? {})) if (!names.has(k)) errs.push({ code: 'ui.theme.unknown_token', params: { token: k, source } });
  };
  // the icon set a theme names is one the registry has (a value no renderer knows would silently draw the default)
  const iconSet = (vals: Record<string, unknown> | undefined, source: string) => {
    const v = vals?.[ICON_SET_KEY];
    if (v !== undefined && !(typeof v === 'string' && ICON_SET_NAMES.includes(v))) errs.push({ code: 'ui.theme.unknown_icon_set', params: { set: String(v), source } });
  };
  // the tile's icon placement is one the renderers draw (a value none knows would silently draw the default)
  const placement = (vals: Record<string, unknown> | undefined, source: string) => {
    for (const key of ICON_PLACEMENT_KEYS) {
      const v = vals?.[key];
      if (v !== undefined && !(typeof v === 'string' && TILE_ICON_PLACEMENTS.includes(v))) errs.push({ code: 'ui.theme.unknown_icon_placement', params: { placement: String(v), source } });
    }
  };
  // a choice token names one of the choices the renderers draw
  const choice = (vals: Record<string, unknown> | undefined, source: string) => {
    for (const [key, allowed] of Object.entries(CHOICE_TOKENS)) {
      const v = vals?.[key];
      if (v !== undefined && !(typeof v === 'string' && allowed.includes(v))) errs.push({ code: 'ui.theme.unknown_choice', params: { token: key, value: String(v), source } });
    }
  };
  unknown(overlay?.set, 'tenant');
  unknown(pack?.set, 'pack');
  choice(overlay?.set, 'tenant');
  choice(pack?.set, 'pack');
  iconSet(overlay?.set, 'tenant');
  iconSet(pack?.set, 'pack');
  placement(overlay?.set, 'tenant');
  placement(pack?.set, 'pack');
  // per-scheme values (a pack's or the agency's): only a scheme the resolver declares, only known token names and icon sets
  for (const [source, schemes] of [['pack', pack?.schemes], ['tenant', overlay?.schemes]] as const)
    for (const [scheme, vals] of Object.entries<any>(schemes ?? {})) {
      if (!Object.hasOwn(resolver.modifiers.scheme, scheme)) errs.push({ code: 'ui.theme.unknown_scheme', params: { scheme, source } });
      unknown(vals, `${source}:${scheme}`);
      iconSet(vals, `${source}:${scheme}`);
      placement(vals, `${source}:${scheme}`);
      choice(vals, `${source}:${scheme}`);
    }
  // per-size values (G-THEME-28): only a size class the schema names, only known token names and icon sets
  for (const [source, sizes] of [['pack', pack?.sizes], ['tenant', overlay?.sizes]] as const)
    for (const [size, vals] of Object.entries<any>(sizes ?? {})) {
      if (!(SIZE_CLASSES as readonly string[]).includes(size)) errs.push({ code: 'ui.theme.unknown_size', params: { size, source } });
      unknown(sizeTokens(vals), `${source}:${size}`);
      iconSet(vals, `${source}:${size}`);
      choice(vals, `${source}:${size}`);
      // per-scheme values inside the size (G-THEME-31): only a scheme the resolver declares, only known token names
      const own = vals?.[SIZE_SCHEMES_KEY];
      if (own !== undefined && (own === null || typeof own !== 'object' || Array.isArray(own))) errs.push({ code: 'ui.theme.unknown_scheme', params: { scheme: String(own), source: `${source}:${size}` } });
      for (const [scheme, sv] of Object.entries<any>(sizeSchemes(vals))) {
        if (!Object.hasOwn(resolver.modifiers.scheme, scheme)) errs.push({ code: 'ui.theme.unknown_scheme', params: { scheme, source: `${source}:${size}` } });
        unknown(sv, `${source}:${size}:${scheme}`);
        iconSet(sv, `${source}:${size}:${scheme}`);
        placement(sv, `${source}:${size}:${scheme}`);
        choice(sv, `${source}:${size}:${scheme}`);
      }
    }
  // from here on, what is drawn: the look's own layers when it is not the classic one
  ({ overlay, pack } = layersOf(resolver, overlay, pack));
  const min = resolver.constraints.min_contrast.text;
  // the contrast pairs hold for the theme as the base draws it and, per scheme, as each size class draws it
  const sizeVariants: (string | undefined)[] = [undefined, ...sizesOf(overlay, pack)];
  for (const scheme of Object.keys(resolver.modifiers.scheme)) {
    for (const size of sizeVariants) {
      const t = compileTheme(core, resolver, overlay, scheme, 'comfortable', pack, size);
      for (const [fg, bg] of themePairs(t, contrastPairs(core))) {
        const r = contrast(t[fg], t[bg]);
        if (!(r >= min)) errs.push({ code: 'ui.theme.contrast_low', params: { scheme, ...(size ? { size } : {}), pair: `${fg}/${bg}`, ratio: r.toFixed(2), min: String(min) } });
      }
    }
  }
  // The body size floor follows the input class (G-THEME-12): a size class is touch or pointer
  // (resolver constraints.input), and min_font_px names each one's floor. The base set and the scheme values reach
  // every size class, so they keep the touch floor; a size class's own values may go down to its input's floor.
  const touch = resolver.constraints.min_font_px.touch;
  const tooSmall = (px: number, input: string, where: Record<string, string>) => {
    const min = resolver.constraints.min_font_px[input] ?? touch;
    if (px < min) errs.push({ code: 'ui.theme.font_too_small', params: { px: String(px), min: String(min), input, ...where } });
  };
  tooSmall(parseFloat(String(overlay?.set?.['font.size.body'] ?? pack?.set?.['font.size.body'] ?? '16')), 'touch', {});
  for (const [size, vals] of Object.entries<any>(overlay?.sizes ?? {})) {
    const input = inputOf(resolver, size);
    tooSmall(parseFloat(String(vals?.['font.size.body'] ?? '16')), input, { size });
    for (const [scheme, sv] of Object.entries<any>(sizeSchemes(vals))) tooSmall(parseFloat(String(sv?.['font.size.body'] ?? '16')), input, { size, scheme });
  }
  for (const [scheme, vals] of Object.entries<any>(overlay?.schemes ?? {})) tooSmall(parseFloat(String(vals?.['font.size.body'] ?? '16')), 'touch', { scheme });
  return errs;
}
