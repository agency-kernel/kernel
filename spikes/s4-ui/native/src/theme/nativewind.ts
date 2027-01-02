// The NativeWind v5 theme (Tailwind CSS v4 `@theme` variables) from the native token set. Each token becomes one CSS
// variable in the Tailwind namespace of its kind, so `bg-surface-base`, `p-4`, `rounded-card` and `text-body` read
// the tokens; `nativeWindVariables` gives the same variables for `<VariableContextProvider>`, which applies a tenant's
// values at run time over the generated defaults.
import { TokenError, type NativeTokens } from './tokens.ts';
import type { NativeValue } from './portable.ts';

/** Token-name prefix → Tailwind v4 theme namespace. The first matching rule wins. */
const NAMESPACES: readonly [prefix: string, namespace: string][] = [
  ['color.', 'color'],
  ['space.', 'spacing'],
  ['radius.', 'radius'],
  ['font.size.', 'text'],
  ['font.weight.', 'font-weight'],
  ['font.family.', 'font'],
  ['font.tracking.', 'tracking'],
  ['font.lineHeight.', 'leading'],
  ['font.label.', 'label'],
  // a small heading's case over a group of items (G-PCL-8)
  ['font.overline.', 'overline'],
  ['shadow.', 'shadow'],
  ['border.width.', 'border-width'],
  ['control.height.', 'control-height'],
  ['control.paddingX.', 'control-padding-x'],
  ['inset.', 'inset'],
  // the theme's icon set (`icons.set`, a set name): a variable native can read when it draws a second set
  ['icons.', 'icons'],
  // where a figure's label sits (G-PCL-9)
  ['figure.', 'figure'],
  // how long a change takes (ds-foundations)
  ['motion.', 'motion'],
  // where the shell's controls stand (ds-nav)
  ['layout.', 'layout'],
  // how a list is drawn (ds-lists)
  ['list.', 'list'],
];

/** For a component token (a block part), the namespace by its value's kind: colours stay usable as `bg-*`/`text-*`. */
const COMPONENT_NAMESPACE: Record<string, string> = { color: 'color', dimension: 'size', fontWeight: 'font-weight', fontFamily: 'font', shadow: 'shadow', string: 'string' };

const kebab = (s: string) => s.replace(/([a-z0-9])([A-Z])/g, '$1-$2').toLowerCase().replace(/\./g, '-');

/**
 * The CSS variable of a token. `type` is its DTCG type (it places component tokens); `componentGroups` are the
 * resolver's component tier. A token no rule places is unknown to the native theme: the build fails.
 */
export function cssVariable(name: string, type: string, componentGroups: readonly string[]): `--${string}` {
  for (const [prefix, ns] of NAMESPACES) if (name.startsWith(prefix)) return `--${ns}-${kebab(name.slice(prefix.length))}`;
  if (componentGroups.includes(name.split('.')[0]) && COMPONENT_NAMESPACE[type]) return `--${COMPONENT_NAMESPACE[type]}-${kebab(name)}`;
  throw new TokenError([`${name}: unknown token (no NativeWind namespace for it; add one in native/src/theme/nativewind.ts)`]);
}

function cssValue(v: NativeValue, type: string, css: boolean): string | number | null {
  if (v === null) return null;
  if (typeof v === 'number') return type === 'dimension' ? `${v}px` : type === 'duration' ? `${v}ms` : v;
  // a family name with a space is quoted in the stylesheet; a run-time variable holds the bare name React Native reads
  if (typeof v === 'string') return css && type === 'fontFamily' && /\s/.test(v) ? `"${v}"` : v;
  if ('em' in v) return `${v.em}em`;
  return v.boxShadow;
}

/**
 * Token CSS variables of one token set: name → value, in token order. A family with no named font is left out (the
 * platform default applies). `css`: values as the stylesheet writes them (quoted family names).
 */
export function nativeWindVariables(t: NativeTokens, componentGroups: readonly string[], css = false): Record<`--${string}`, string | number> {
  const out: Record<`--${string}`, string | number> = {};
  const owner: Record<string, string> = {};
  const clash: string[] = [];
  for (const [name, v] of Object.entries(t.values)) {
    const key = cssVariable(name, t.types[name], componentGroups);
    if (owner[key]) clash.push(`${name}: ${key} is also ${owner[key]}`);
    owner[key] = name;
    const value = cssValue(v, t.types[name], css);
    if (value !== null) out[key] = value;
  }
  if (clash.length) throw new TokenError(clash);
  return out;
}

/**
 * The generated stylesheet: the base token set in `@theme` (so Tailwind generates the utilities) and, for each other
 * scheme, the variables that differ, under the media query NativeWind maps to the device setting.
 */
export function nativeWindCss(base: Record<string, string | number>, schemes: Record<string, { media: string; vars: Record<string, string | number> }>, header: string): string {
  const lines = (vars: Record<string, string | number>, indent: string) => Object.entries(vars).map(([k, v]) => `${indent}${k}: ${v};`);
  const out = [`/* ${header} */`, '@theme {', ...lines(base, '  '), '}'];
  for (const s of Object.values(schemes)) {
    const diff = Object.fromEntries(Object.entries(s.vars).filter(([k, v]) => base[k] !== v));
    if (Object.keys(diff).length) out.push('', `${s.media} {`, '  :root {', ...lines(diff, '    '), '  }', '}');
  }
  return out.join('\n') + '\n';
}
