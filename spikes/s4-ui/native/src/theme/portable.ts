// Resolved design tokens (DTCG values, `resolveTokens` in compiler/src/tokens.ts) as React Native values. Pure data
// in, pure data out: no React Native import, so the generator and the unit tests run it under Node.
//
// Platform-neutral means a value any renderer can read without a browser: a DTCG colour, dimension, shadow, font
// family, weight or number. `strict` (the core token file) accepts only those. A tenant or pack overlay may still give
// a hex string, a `16px` length, an `rgb()` colour or a CSS box-shadow string (the forms the overlay files use today);
// `strict: false` reads them too, and every other string form is refused there as well.

/** A shadow as React Native draws it: `boxShadow` (RN 0.76+, every platform) and the legacy iOS/Android fields. */
export type NativeShadow = {
  boxShadow: string;
  shadowColor: string;
  shadowOpacity: number;
  shadowOffset: { width: number; height: number };
  shadowRadius: number;
  elevation: number;
};

/** A length relative to the text's own font size (letter spacing): multiply by the font size. */
export type Em = { em: number };

export type NativeValue = string | number | Em | NativeShadow | null;

export type PortableOptions = { strict: boolean };

export class NotPortable extends Error {}

const GENERIC_FAMILIES = new Set(['serif', 'sans-serif', 'monospace', 'cursive', 'fantasy', 'system-ui', 'ui-serif', 'ui-sans-serif', 'ui-monospace', 'ui-rounded', 'math', 'emoji', 'fangsong']);
const WEIGHTS: Record<string, number> = { thin: 100, hairline: 100, 'extra-light': 200, 'ultra-light': 200, light: 300, normal: 400, regular: 400, book: 400, medium: 500, 'semi-bold': 600, 'demi-bold': 600, bold: 700, 'extra-bold': 800, 'ultra-bold': 800, black: 900, heavy: 900 };
const REM_PX = 16;

const isObj = (v: unknown): v is Record<string, any> => !!v && typeof v === 'object' && !Array.isArray(v);
const round = (n: number) => Math.round(n * 1000) / 1000;

function rgba(r: number, g: number, b: number, a: number): string {
  if (a <= 0) return 'transparent';
  const hex = '#' + [r, g, b].map((c) => Math.round(c).toString(16).padStart(2, '0')).join('');
  return a >= 1 ? hex : `rgba(${Math.round(r)}, ${Math.round(g)}, ${Math.round(b)}, ${round(a)})`;
}

function hexChannels(hex: string): [number, number, number, number] | null {
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(hex.trim());
  if (!m) return null;
  let h = m[1];
  if (h.length === 3) h = [...h].map((c) => c + c).join('');
  const n = (i: number) => parseInt(h.slice(i, i + 2), 16);
  return [n(0), n(2), n(4), h.length === 8 ? n(6) / 255 : 1];
}

/** A colour as `#rrggbb`, `rgba(r, g, b, a)` or `transparent`. */
export function color(v: unknown, o: PortableOptions): string {
  if (isObj(v)) {
    const a = typeof v.alpha === 'number' ? v.alpha : 1;
    if (v.colorSpace !== undefined && v.colorSpace !== 'srgb') throw new NotPortable(`colour space ${v.colorSpace} (only srgb)`);
    if (typeof v.hex === 'string') {
      const c = hexChannels(v.hex);
      if (!c) throw new NotPortable(`colour hex ${v.hex}`);
      return rgba(c[0], c[1], c[2], a);
    }
    if (Array.isArray(v.components) && v.components.length === 3 && v.components.every((x: unknown) => typeof x === 'number'))
      return rgba(v.components[0] * 255, v.components[1] * 255, v.components[2] * 255, a);
    throw new NotPortable(`colour ${JSON.stringify(v)}`);
  }
  if (typeof v === 'string') {
    const c = hexChannels(v);
    if (c) return rgba(...c);
    if (!o.strict) {
      if (v.trim() === 'transparent') return 'transparent';
      const m = /^rgba?\(\s*(\d+(?:\.\d+)?)[\s,]+(\d+(?:\.\d+)?)[\s,]+(\d+(?:\.\d+)?)\s*(?:[/,]\s*(\d*\.?\d+)(%?))?\s*\)$/.exec(v.trim());
      if (m) return rgba(+m[1], +m[2], +m[3], m[4] === undefined ? 1 : m[5] ? +m[4] / 100 : +m[4]);
    }
  }
  throw new NotPortable(`colour ${JSON.stringify(v)}`);
}

/** A dimension in density-independent pixels, or an `Em` for a length relative to the font size. */
export function dimension(v: unknown, o: PortableOptions): number | Em {
  let value: number, unit: string;
  if (isObj(v) && typeof v.value === 'number' && typeof v.unit === 'string') ({ value, unit } = v as { value: number; unit: string });
  else if (!o.strict && typeof v === 'string' && /^-?\d*\.?\d+(px|rem|em)$/.test(v.trim())) {
    const m = /^(-?\d*\.?\d+)(px|rem|em)$/.exec(v.trim())!;
    [value, unit] = [parseFloat(m[1]), m[2]];
  } else throw new NotPortable(`dimension ${JSON.stringify(v)}`);
  if (unit === 'px') return value;
  if (unit === 'rem') return value * REM_PX;
  if (unit === 'em') return { em: value };
  throw new NotPortable(`dimension unit ${unit}`);
}

const px = (v: unknown, o: PortableOptions, what: string): number => {
  const d = dimension(v, o);
  if (typeof d !== 'number') throw new NotPortable(`${what} in em`);
  return d;
};

/** The family a native text uses: the first named family (generic CSS keywords are fallbacks only), or null for the platform's default. */
export function fontFamily(v: unknown): string | null {
  const list = Array.isArray(v) ? v : [v];
  if (list.length === 0 || !list.every((f) => typeof f === 'string' && f.trim() !== '' && !/[;{}()]/.test(f))) throw new NotPortable(`font family ${JSON.stringify(v)}`);
  return (list as string[]).find((f) => !GENERIC_FAMILIES.has(f.trim().toLowerCase())) ?? null;
}

/** A font weight as React Native writes it (`'100'` … `'900'`). */
export function fontWeight(v: unknown): string {
  const n = typeof v === 'number' ? v : typeof v === 'string' ? (WEIGHTS[v.toLowerCase()] ?? (/^\d{3}$/.test(v) ? +v : NaN)) : NaN;
  if (!(n >= 1 && n <= 1000)) throw new NotPortable(`font weight ${JSON.stringify(v)}`);
  return String(Math.round(n / 100) * 100);
}

type ShadowLayer = { color: string; x: number; y: number; blur: number; spread: number; inset: boolean };

function shadowLayer(v: unknown, o: PortableOptions): ShadowLayer {
  if (isObj(v)) {
    return { color: color(v.color, o), x: px(v.offsetX, o, 'shadow offset'), y: px(v.offsetY, o, 'shadow offset'), blur: px(v.blur, o, 'shadow blur'), spread: v.spread === undefined ? 0 : px(v.spread, o, 'shadow spread'), inset: v.inset === true };
  }
  if (!o.strict && typeof v === 'string') {
    // CSS box-shadow in an overlay: [inset] x y [blur [spread]] colour
    const m = /^(inset\s+)?(-?[\d.]+(?:px)?)\s+(-?[\d.]+(?:px)?)(?:\s+([\d.]+(?:px)?))?(?:\s+(-?[\d.]+(?:px)?))?\s+(.+)$/.exec(v.trim());
    if (m) {
      const n = (s?: string) => (s === undefined ? 0 : parseFloat(s));
      return { color: color(m[6], o), x: n(m[2]), y: n(m[3]), blur: n(m[4]), spread: n(m[5]), inset: !!m[1] };
    }
  }
  throw new NotPortable(`shadow ${JSON.stringify(v)}`);
}

/** Opacity and colour split for the legacy shadow fields (they take an opaque colour and a separate opacity). */
function splitAlpha(c: string): [string, number] {
  const m = /^rgba\((\d+), (\d+), (\d+), ([\d.]+)\)$/.exec(c);
  if (m) return [rgba(+m[1], +m[2], +m[3], 1), +m[4]];
  return c === 'transparent' ? ['#000000', 0] : [c, 1];
}

export function shadow(v: unknown, o: PortableOptions): NativeShadow {
  const layers = (Array.isArray(v) ? v : [v]).map((l) => shadowLayer(l, o));
  if (layers.length === 0) throw new NotPortable('shadow with no layer');
  const first = layers.find((l) => !l.inset) ?? layers[0];
  const [shadowColor, shadowOpacity] = splitAlpha(first.color);
  return {
    boxShadow: layers.map((l) => `${l.inset ? 'inset ' : ''}${l.x}px ${l.y}px ${l.blur}px ${l.spread}px ${l.color}`).join(', '),
    shadowColor,
    shadowOpacity,
    shadowOffset: { width: first.x, height: first.y },
    shadowRadius: first.blur / 2,
    // Android's elevation is a single depth: the blur radius is the closest single number to it
    elevation: Math.round(first.blur / 2),
  };
}

/** A keyword string (text transform and the like): letters and dashes only, never a CSS function or a length. */
export function keyword(v: unknown): string {
  if (typeof v === 'string' && /^[a-z][a-z-]*$/.test(v)) return v;
  throw new NotPortable(`string ${JSON.stringify(v)}`);
}

/** One resolved token as a native value; throws NotPortable for a value a native renderer cannot read. */
export function portable(type: string, v: unknown, o: PortableOptions): NativeValue {
  switch (type) {
    case 'color':
      return color(v, o);
    case 'dimension':
      return dimension(v, o);
    case 'duration': {
      // milliseconds, as React Native's animations take them
      const ms = isObj(v) && v.unit === 'ms' ? v.value : typeof v === 'string' && /^\d+ms$/.test(v) ? parseInt(v, 10) : NaN;
      if (typeof ms === 'number' && ms >= 0) return ms;
      throw new NotPortable(`duration ${JSON.stringify(v)}`);
    }
    case 'fontFamily':
      return fontFamily(v);
    case 'fontWeight':
      return fontWeight(v);
    case 'number':
      if (typeof v === 'number' && Number.isFinite(v)) return v;
      throw new NotPortable(`number ${JSON.stringify(v)}`);
    case 'shadow':
      return shadow(v, o);
    case 'string':
      return keyword(v);
    default:
      throw new NotPortable(`unknown token type ${type}`);
  }
}
