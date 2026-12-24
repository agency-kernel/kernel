// The brand on the web (G-THEME-6-7-3), platform-neutral: which logo a side panel shows. The build writes
// `theme/<tenant>/brand.json` and, for a brand with fonts, the stylesheet of their @font-face rules (compiler/src/brand.ts,
// G-THEME-32); a tenant without assets has no logo, no favicon and no fonts: the shell looks as before.
export type BrandFont = { family: string; src: string; weight?: number; style?: string };
/** `backgrounds`: the call's background pictures by name (row k-call-controls), only when the brand has some. */
export type Brand = { logo: { full?: string; mark?: string; icon?: string }; favicon?: string; fonts: BrandFont[]; fontsCss?: string; backgrounds?: Record<string, string> };

/** The logo of a navigation pattern: the full logo heads a sidebar, the mark a rail; bottom tabs show none. */
export function logoFor(brand: Brand | null, pattern: string): string | undefined {
  if (!brand) return undefined;
  if (pattern === 'sidebar') return brand.logo.full ?? brand.logo.mark;
  if (pattern === 'rail') return brand.logo.mark ?? brand.logo.icon;
  return undefined;
}
