// Text as the look draws it: every text and input of the phone app takes the theme's font here, so a block names none.
// A browser reads the theme's list of fonts and the brand's font sheet (shell/brand-fonts.web.ts). A device draws a font
// only when the app ships its file (app.json, the expo-font plugin): the list's first shipped name, else its own font.
import { createContext, useContext } from 'react';
import { Platform, Text as RNText, TextInput as RNInput, type TextInputProps, type TextProps } from 'react-native';

export type Theme = Record<string, string>;
export const ThemeCtx = createContext<Theme>({});

/** The families in the app's binary: native/app.json holds the file of every weight the looks use (tested). */
export const SHIPPED = ['Schibsted Grotesk'];

/** A theme's font list (`"Brand Sans", "Schibsted Grotesk", sans-serif`) as this platform takes it. */
export function familyFor(list: string | undefined, os: string = Platform.OS): string | undefined {
  if (os === 'web' || !list) return list;
  return list.split(',').map((f) => f.trim().replace(/^["']|["']$/g, '')).find((f) => SHIPPED.includes(f));
}

const useFamily = () => ({ fontFamily: familyFor(useContext(ThemeCtx)['font.family.body']) });
export const Text = (p: TextProps) => <RNText {...p} style={[useFamily(), p.style]} />;
export const TextInput = (p: TextInputProps & { ref?: React.Ref<RNInput> }) => <RNInput {...p} style={[useFamily(), p.style]} />;
