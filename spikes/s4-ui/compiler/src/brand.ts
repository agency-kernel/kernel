// The brand's files (G-THEME-6-7-3): the logo per slot and scheme, the favicon and the web fonts a theme overlay
// names under `assets`, and the call's background pictures (row k-call-controls). The build copies each file next to the theme files and writes `theme/<tenant>/brand.json`, which
// the web shell reads: the logo at the head of the side panel, the favicon. The fonts' @font-face rules go in
// `theme/<tenant>/brand-fonts.css`, which the shell links: the CSP (`default-src 'self'`) refuses inline CSS (G-THEME-32). Every path is an
// AssetRef (relative, no `..`), and the copy refuses a file that resolves outside the tenant directory.
import { copyFileSync, existsSync, mkdirSync, realpathSync, statSync } from 'node:fs';
import { dirname, join, sep } from 'node:path';

type SchemeAsset = string | Partial<Record<'light' | 'dark' | 'high-contrast', string>>;
export type BrandAssets = {
  logo?: { full?: SchemeAsset; mark?: SchemeAsset; icon?: SchemeAsset };
  favicon?: string;
  /** `weight`: one weight, or the range of a variable font (`400 900`; the platform's own fonts only). */
  fonts?: { family: string; src: string; weight?: number | string; style?: 'normal' | 'italic' }[];
  /** Row k-call-controls: the pictures a person may put behind them in a call, by name. */
  backgrounds?: Record<string, string>;
};
/** What the shell reads for one scheme: URLs relative to the app, and the font faces. */
export type Brand = {
  logo: { full?: string; mark?: string; icon?: string };
  favicon?: string;
  fonts: { family: string; src: string; weight?: number | string; style?: string }[];
  /** The stylesheet of the fonts' @font-face rules (G-THEME-32): a linked file, which the CSP allows, not inline CSS. */
  fontsCss?: string;
  /** The call's background pictures by name (row k-call-controls), only when the brand has some. */
  backgrounds?: Record<string, string>;
};

/** The stylesheet the build writes next to `brand.json` when the brand has fonts. */
export const BRAND_FONTS_CSS = 'brand-fonts.css';
const FORMAT: Record<string, string> = { woff2: 'woff2', woff: 'woff', ttf: 'truetype', otf: 'opentype' };

/** One @font-face rule per font (the schema keeps family names and paths to plain characters). */
export function fontFaceCss(fonts: Brand['fonts']): string {
  return fonts
    .filter((f) => /^[A-Za-z0-9][A-Za-z0-9 -]{0,59}$/.test(f.family) && /^[a-z0-9_./-]+$/.test(f.src))
    .map((f) => {
      const ext = f.src.split('.').pop() ?? '';
      return `@font-face { font-family: "${f.family}"; src: url("${f.src}") format("${FORMAT[ext] ?? ext}"); font-weight: ${f.weight ?? 400}; font-style: ${f.style ?? 'normal'}; font-display: swap; }`;
    })
    .join('\n');
}

const SLOTS = ['full', 'mark', 'icon'] as const;

/** The file of a slot for a scheme: its own, else the light one (high contrast and dark fall back to it). */
function pick(a: SchemeAsset | undefined, scheme: string): string | undefined {
  if (a === undefined || typeof a === 'string') return a;
  return (a as Record<string, string>)[scheme] ?? a.light;
}

/** Every file the assets name, once each. */
export function brandFiles(assets: BrandAssets | undefined): string[] {
  const out = new Set<string>();
  for (const s of SLOTS) {
    const a = assets?.logo?.[s];
    if (typeof a === 'string') out.add(a);
    else if (a) for (const v of Object.values(a)) if (v) out.add(v);
  }
  if (assets?.favicon) out.add(assets.favicon);
  for (const f of assets?.fonts ?? []) out.add(f.src);
  for (const b of Object.values(assets?.backgrounds ?? {})) out.add(b);
  return [...out];
}

/**
 * The brand of one scheme, each file under `base` (`brand/<tenant>/`); `fontsCss` is the URL of the fonts' stylesheet,
 * named only when there are fonts. No assets: no logo, no favicon, no fonts.
 */
export function brandFor(assets: BrandAssets | undefined, scheme: string, base: string, fontsCss?: string): Brand {
  const url = (p: string | undefined) => (p === undefined ? undefined : `${base}${p}`);
  const logo: Brand['logo'] = {};
  for (const s of SLOTS) {
    const u = url(pick(assets?.logo?.[s], scheme));
    if (u) logo[s] = u;
  }
  return {
    logo,
    ...(assets?.favicon ? { favicon: url(assets.favicon) } : {}),
    fonts: (assets?.fonts ?? []).map((f) => ({ family: f.family, src: url(f.src)!, ...(f.weight ? { weight: f.weight } : {}), ...(f.style ? { style: f.style } : {}) })),
    ...(assets?.fonts?.length && fontsCss ? { fontsCss } : {}),
    ...(assets?.backgrounds && Object.keys(assets.backgrounds).length ? { backgrounds: Object.fromEntries(Object.entries(assets.backgrounds).map(([n, p]) => [n, url(p)!])) } : {}),
  };
}

/**
 * Copies the brand's files from the tenant directory to `out`. A file that is missing, not a plain file, or that
 * resolves outside the tenant directory (a symlink out) is refused: the list of refusals is returned, nothing is
 * copied for them.
 */
export function copyBrandFiles(assets: BrandAssets | undefined, from: string, out: string): string[] {
  const root = realpathSync(from);
  const bad: string[] = [];
  for (const p of brandFiles(assets)) {
    const src = join(from, p);
    if (!existsSync(src)) {
      bad.push(`${p}: no such file`);
      continue;
    }
    const real = realpathSync(src);
    if (!real.startsWith(root + sep) || !statSync(real).isFile()) {
      bad.push(`${p}: not a file inside the tenant directory`);
      continue;
    }
    mkdirSync(dirname(join(out, p)), { recursive: true });
    copyFileSync(real, join(out, p));
  }
  return bad;
}
