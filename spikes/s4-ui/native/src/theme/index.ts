// The native theme (lane KN-1): design tokens → NativeWind v5 variables and a react-native-paper theme, plus Lucide
// icons for the registry's icon names. Blocks read the theme through NativeThemeProvider / useNativeTheme.
export { NativeThemeProvider, useNativeTheme, coreTokens, CORE_TOKENS, type NativeTheme } from './context.tsx';
export { Icon } from './Icon.tsx';
export { LUCIDE, isIconName, type IconName } from './icon-names.ts';
export { paperTheme, PAPER_COLORS, PAPER_ELEVATION, PAPER_TYPE } from './paper.ts';
export { nativeWindVariables, cssVariable } from './nativewind.ts';
export { nativeTokens, tokenValue, tokenColor, tokenNumber, TokenError, type NativeTokens, type ResolvedToken } from './tokens.ts';
export type { NativeValue, NativeShadow, Em } from './portable.ts';
