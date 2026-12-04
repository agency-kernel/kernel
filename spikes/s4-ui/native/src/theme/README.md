# Native theme (lane KN-1)

Both native themes come from the DTCG token file (`fixtures/core/tokens.core.tokens.json` and its resolver):

```
tokens (DTCG) --resolveTokens--> resolved per (scheme, density) --nativeTokens--> NativeTokens
                                                                   |-- nativeWindVariables --> generated/tokens.css (@theme) + run-time variables
                                                                   '-- paperTheme ---------> react-native-paper MD3 theme
```

- `npm run theme:native` writes `generated/` (never edit it); `npm run theme:native:check` and `theme.test.ts` fail
  when it is stale.
- A token no NativeWind namespace places (`nativewind.ts`), a Paper slot naming a token the file lacks (`paper.ts`),
  or a value that is not platform-neutral (`portable.ts`: a CSS string in the core file) fails the generator.
- Blocks: wrap the app in `<NativeThemeProvider tokens={...}>`, then use `className` utilities (`bg-surface-base`,
  `text-text-default`, `p-4`, `rounded-card`, `text-body`, `font-body`, component parts such as
  `bg-nav-item-current-background`), Paper components, or `useNativeTheme()` for raw values. Never a literal colour.
- Icons: `<Icon name="calendar" />` takes the registry names the web uses (`runtime/src/registry/icons.ts`) and draws
  the Lucide icon of `icon-names.ts`.
- NativeWind needs the app to import `global.css` once and Metro to run `withNativeWind` (the shell's setup).

Known limits: unitless line heights (`--leading-*`) are ratios, so pass `lineHeight` as size × ratio in style code;
letter spacing in `em` is a ratio of the font size (`{ em }` in NativeTokens); a font family is the first named one
(Inter by default), which a native build must load (expo-font) before the real native check.

Release candidates: `nativewind` 5.0.0-rc.2 and `react-native-css` 4.0.0-rc.1 are pinned exactly (native/package.json)
because NativeWind v5 has no final release yet. Move both to their final releases when they ship, and run
`npm run theme:native:check` and `theme.test.ts` again.
