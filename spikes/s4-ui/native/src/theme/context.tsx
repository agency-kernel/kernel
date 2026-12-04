// The native theme in React: react-native-paper's provider with the Paper theme, NativeWind's variable context with
// the token variables (so `className` utilities read this token set, not only the generated defaults), and a context
// that blocks read for raw token values. All three come from one NativeTokens set.
import { createContext, useContext, useMemo, type ReactNode } from 'react';
import { VariableContextProvider } from 'nativewind';
import { PaperProvider } from 'react-native-paper';
import type { MD3Theme } from 'react-native-paper';
import { nativeWindVariables } from './nativewind.ts';
import { paperTheme } from './paper.ts';
import type { NativeTokens } from './tokens.ts';
import generated from './generated/native-tokens.json';

export type NativeTheme = { tokens: NativeTokens; paper: MD3Theme };

/** The core token sets the generator wrote, by `<scheme>-<density>`. */
export const CORE_TOKENS = generated.sets as unknown as Record<string, NativeTokens>;
const COMPONENT_GROUPS: readonly string[] = generated.componentGroups;

/** The core theme of a scheme and density (light, comfortable when the pair is unknown). */
export function coreTokens(scheme = 'light', density = 'comfortable'): NativeTokens {
  return CORE_TOKENS[`${scheme}-${density}`] ?? CORE_TOKENS['light-comfortable'];
}

const Ctx = createContext<NativeTheme | null>(null);

/** The theme around a block; outside a provider, the core light theme. */
export function useNativeTheme(): NativeTheme {
  const t = useContext(Ctx);
  return useMemo(() => t ?? { tokens: coreTokens(), paper: paperTheme(coreTokens()) }, [t]);
}

export function NativeThemeProvider({ tokens, children }: { tokens: NativeTokens; children: ReactNode }): ReactNode {
  const theme = useMemo<NativeTheme>(() => ({ tokens, paper: paperTheme(tokens) }), [tokens]);
  const vars = useMemo(() => nativeWindVariables(tokens, COMPONENT_GROUPS), [tokens]);
  return (
    <Ctx.Provider value={theme}>
      <PaperProvider theme={theme.paper}>
        <VariableContextProvider value={vars}>{children}</VariableContextProvider>
      </PaperProvider>
    </Ctx.Provider>
  );
}
