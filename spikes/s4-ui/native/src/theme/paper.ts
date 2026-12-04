// The react-native-paper (Material Design 3) theme from the native token set. Every slot names the token it reads in
// the tables below; a slot that names a token the token file does not have fails the build. Only the type is
// imported from react-native-paper, so this runs under Node (generator and tests).
import type { MD3Theme } from 'react-native-paper';
import { TokenError, tokenColor, tokenNumber, tokenValue, type NativeTokens } from './tokens.ts';

type MD3Colors = MD3Theme['colors'];
type ColorSlot = Exclude<keyof MD3Colors, 'elevation'>;
type TypeSlot = Exclude<keyof MD3Theme['fonts'], 'default'>;

/** MD3 colour role → token. Containers use the soft and raised surfaces; "on" roles their text tokens. */
export const PAPER_COLORS: Readonly<Record<ColorSlot, string>> = {
  primary: 'color.brand.primary',
  onPrimary: 'color.brand.onPrimary',
  primaryContainer: 'color.brand.soft',
  onPrimaryContainer: 'color.brand.text',
  secondary: 'color.brand.secondary',
  onSecondary: 'color.brand.onSecondary',
  secondaryContainer: 'color.surface.raised',
  onSecondaryContainer: 'color.text.default',
  tertiary: 'color.brand.tertiary',
  onTertiary: 'color.brand.onTertiary',
  tertiaryContainer: 'color.surface.raised',
  onTertiaryContainer: 'color.text.default',
  background: 'color.surface.base',
  onBackground: 'color.text.default',
  surface: 'color.surface.base',
  onSurface: 'color.text.default',
  surfaceVariant: 'color.surface.raised',
  onSurfaceVariant: 'color.text.muted',
  surfaceDisabled: 'color.surface.border',
  onSurfaceDisabled: 'color.text.muted',
  error: 'color.status.danger',
  onError: 'color.text.inverse',
  errorContainer: 'color.status.dangerSoft',
  onErrorContainer: 'color.status.onDanger',
  outline: 'color.surface.border',
  outlineVariant: 'color.surface.border',
  inverseSurface: 'color.text.default',
  inverseOnSurface: 'color.surface.base',
  inversePrimary: 'color.brand.soft',
  shadow: 'shadow.raised',
  scrim: 'color.overlay.scrim',
  backdrop: 'color.overlay.scrim',
};

/** MD3 elevation level → surface token (level 0 is the clear surface). */
export const PAPER_ELEVATION: Readonly<Record<keyof MD3Colors['elevation'], string>> = {
  level0: 'color.surface.clear',
  level1: 'color.surface.base',
  level2: 'color.surface.raised',
  level3: 'color.surface.raised',
  level4: 'color.surface.raised',
  level5: 'color.surface.raised',
};

type TypeSpec = { size: string; weight: string; family: string; lineHeight: string; tracking: string };
const spec = (size: string, weight: string, heading: boolean, tracking = 'font.tracking.normal'): TypeSpec => ({
  size: `font.size.${size}`,
  weight: `font.weight.${weight}`,
  family: heading ? 'font.family.heading' : 'font.family.body',
  lineHeight: heading ? 'font.lineHeight.heading' : 'font.lineHeight.body',
  tracking,
});

/** MD3 type scale → tokens. The token scale is shorter than MD3's: the large display steps share the display size. */
export const PAPER_TYPE: Readonly<Record<TypeSlot, TypeSpec>> = {
  displayLarge: spec('display', 'bold', true, 'font.tracking.tight'),
  displayMedium: spec('display', 'bold', true, 'font.tracking.tight'),
  displaySmall: spec('display', 'strong', true, 'font.tracking.tight'),
  headlineLarge: spec('display', 'strong', true),
  headlineMedium: spec('title', 'strong', true),
  headlineSmall: spec('heading', 'strong', true),
  titleLarge: spec('title', 'strong', true),
  titleMedium: spec('lead', 'strong', true),
  titleSmall: spec('body', 'strong', true),
  labelLarge: spec('small', 'medium', false, 'font.label.tracking'),
  labelMedium: spec('caption', 'medium', false, 'font.label.tracking'),
  labelSmall: spec('caption', 'medium', false, 'font.label.tracking'),
  bodyLarge: spec('body', 'regular', false),
  bodyMedium: spec('small', 'regular', false),
  bodySmall: spec('caption', 'regular', false),
};

/** A family token as Paper reads it: the named family, or the platform default (`System`/`sans-serif`) as ''. */
function family(t: NativeTokens, name: string): string {
  const v = tokenValue(t, name);
  if (v !== null && typeof v !== 'string') throw new TokenError([`${name}: not a font family`]);
  return v ?? '';
}

function letterSpacing(t: NativeTokens, name: string, fontSize: number): number {
  const v = tokenValue(t, name);
  if (typeof v === 'number') return v;
  if (v && typeof v === 'object' && 'em' in v) return Math.round(v.em * fontSize * 100) / 100;
  throw new TokenError([`${name}: not a letter spacing`]);
}

function shadowColor(t: NativeTokens, name: string): string {
  const v = tokenValue(t, name);
  if (v && typeof v === 'object' && 'shadowColor' in v) return v.shadowColor;
  return tokenColor(t, name);
}

type Tables = { colors: Readonly<Record<ColorSlot, string>>; elevation: Readonly<Record<keyof MD3Colors['elevation'], string>>; type: Readonly<Record<TypeSlot, TypeSpec>> };

/** The Paper theme of one token set. `tables` replaces the slot tables (tests). Collects every problem, then fails. */
export function paperTheme(t: NativeTokens, tables: Tables = { colors: PAPER_COLORS, elevation: PAPER_ELEVATION, type: PAPER_TYPE }): MD3Theme {
  const problems: string[] = [];
  const attempt = <T,>(f: () => T, fallback: T): T => {
    try {
      return f();
    } catch (e) {
      if (!(e instanceof TokenError)) throw e;
      problems.push(...e.problems);
      return fallback;
    }
  };
  const colors = Object.fromEntries(
    Object.entries(tables.colors).map(([slot, name]) => [slot, attempt(() => (slot === 'shadow' ? shadowColor(t, name) : tokenColor(t, name)), '')]),
  ) as Omit<MD3Colors, 'elevation'>;
  const elevation = Object.fromEntries(Object.entries(tables.elevation).map(([lvl, name]) => [lvl, attempt(() => tokenColor(t, name), '')])) as MD3Colors['elevation'];
  const fonts = Object.fromEntries(
    Object.entries(tables.type).map(([slot, s]) => {
      const fontSize = attempt(() => tokenNumber(t, s.size), 0);
      return [
        slot,
        {
          fontFamily: attempt(() => family(t, s.family), ''),
          fontWeight: attempt(() => tokenValue(t, s.weight) as MD3Theme['fonts']['bodyLarge']['fontWeight'], '400'),
          fontSize,
          lineHeight: Math.round(fontSize * attempt(() => tokenNumber(t, s.lineHeight), 1)),
          letterSpacing: attempt(() => letterSpacing(t, s.tracking, fontSize), 0),
        },
      ];
    }),
  ) as Omit<MD3Theme['fonts'], 'default'>;
  const roundness = attempt(() => tokenNumber(t, 'radius.sm'), 4);
  const defaultFont = { fontFamily: attempt(() => family(t, 'font.family.body'), ''), fontWeight: attempt(() => tokenValue(t, 'font.weight.regular') as MD3Theme['fonts']['default']['fontWeight'], '400'), letterSpacing: 0 };
  if (problems.length) throw new TokenError(problems);
  return {
    dark: t.scheme === 'dark',
    mode: 'exact',
    roundness,
    version: 3,
    isV3: true,
    animation: { scale: 1 },
    colors: { ...colors, elevation },
    fonts: { ...fonts, default: defaultFont },
  };
}
