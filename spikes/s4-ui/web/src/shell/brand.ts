// The brand on the web (G-THEME-6-7-3), platform-neutral: which logo a side panel shows and the @font-face rules of the
// brand's web fonts. The build writes `theme/<tenant>/brand.json` (compiler/src/brand.ts); a tenant without assets
// has no logo, no favicon and no fonts: the shell looks as before.
export type BrandFont = { family: string; src: string; weight?: number; style?: string };
export type Brand = { logo: { full?: string; mark?: string; icon?: string }; favicon?: string; fonts: BrandFont[] };

/** The logo of a navigation pattern: the full logo heads a sidebar, the mark a rail; bottom tabs show none. */
export function logoFor(brand: Brand | null, pattern: string): string | undefined {
  if (!brand) return undefined;
  if (pattern === 'sidebar') return brand.logo.full ?? brand.logo.mark;
  if (pattern === 'rail') return brand.logo.mark ?? brand.logo.icon;
  return undefined;
}

const FORMAT: Record<string, string> = { woff2: 'woff2', woff: 'woff', ttf: 'truetype', otf: 'opentype' };

/** One @font-face rule per font (the schema keeps family names and paths to plain characters). */
export function fontFaceCss(fonts: readonly BrandFont[]): string {
  return fonts
    .filter((f) => /^[A-Za-z0-9][A-Za-z0-9 -]{0,59}$/.test(f.family) && /^[a-z0-9_./-]+$/.test(f.src))
    .map((f) => {
      const ext = f.src.split('.').pop() ?? '';
      return `@font-face { font-family: "${f.family}"; src: url("${f.src}") format("${FORMAT[ext] ?? ext}"); font-weight: ${f.weight ?? 400}; font-style: ${f.style ?? 'normal'}; font-display: swap; }`;
    })
    .join('\n');
}
