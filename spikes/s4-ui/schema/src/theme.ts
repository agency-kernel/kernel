// The agency's theme overlay and a pack's design tokens.
import { z } from 'zod';
import { Density, SIZE_CLASSES } from './common.ts';
import { AssetRef } from './refs.ts';

/** Values for one size class only (a phone's grey ground, larger card radii): same names as `set`, plus
 *  `schemes: { <scheme>: {...} }` for values of that size in one scheme only (G-THEME-31: a phone's dark ground). */
const SizeValues = z.partialRecord(z.enum(SIZE_CLASSES), z.record(z.string(), z.unknown()));

/** One image, or one per scheme (a light and a dark logo). */
const SchemeAsset = z.union([AssetRef, z.partialRecord(z.enum(['light', 'dark', 'high-contrast']), AssetRef)]);
/** The brand's files (paths inside the pack or tenant directory): copied by the build, referenced by the shell. */
export const BrandAssets = z
  .object({
    logo: z.object({ full: SchemeAsset.optional(), mark: SchemeAsset.optional(), icon: SchemeAsset.optional() }).strict().optional(),
    favicon: AssetRef.optional(),
    /** Web fonts the build ships: a family name (what `font.family.*` names) and its file, one entry per weight/style. */
    fonts: z
      .array(
        z
          .object({
            family: z.string().regex(/^[A-Za-z0-9][A-Za-z0-9 -]{0,59}$/),
            src: AssetRef.refine((p) => /\.(woff2?|ttf|otf)$/.test(p), 'a font file (.woff2, .woff, .ttf, .otf)'),
            weight: z.number().int().min(100).max(900).optional(),
            style: z.enum(['normal', 'italic']).optional(),
          })
          .strict(),
      )
      .max(8)
      .optional(),
    /**
     * Row k-call-controls: the pictures a person may put behind them in a call, by name. `video.backgrounds` names
     * which of them the agency offers; a name without a file here is not offered.
     */
    backgrounds: z
      .record(z.string().regex(/^[a-z0-9][a-z0-9_-]{0,39}$/), AssetRef.refine((p) => /\.(png|jpe?g|webp)$/.test(p), 'a picture (.png, .jpg, .jpeg, .webp)'))
      .refine((r) => Object.keys(r).length <= 12, 'at most 12 pictures')
      .optional(),
  })
  .strict();

/**
 * The look (ds-foundations): `classic` draws the values of the pack and the agency; `modern` is a look of its own
 * (`looks.modern` in the token resolver), which reads `brand` and none of them. The agency's word wins over the pack's.
 */
export const Look = z.enum(['classic', 'modern']);
/** What an agency gives a look that is not the classic one, beside its logo: its colour, a second one, its font. */
const LookBrand = z
  .object({
    color: z.string().regex(/^#[0-9a-fA-F]{6}$/),
    second: z.string().regex(/^#[0-9a-fA-F]{6}$/),
    font: z.string().regex(/^[A-Za-z0-9][A-Za-z0-9 -]{0,59}$/),
  })
  .partial()
  .strict();

export const ThemeOverlay = z
  .object({
    format: z.literal('ui/1'),
    extends: z.string().optional(),
    look: Look.optional(),
    brand: LookBrand.optional(),
    set: z.record(z.string(), z.unknown()),
    /**
     * Values for one scheme only, over `set` (a brand colour lighter in dark, a field fill per scheme). Same names as
     * `set`; an unknown scheme or token name is refused (`ui.theme.unknown_scheme`, `ui.theme.unknown_token`).
     */
    schemes: z.partialRecord(z.enum(['light', 'dark', 'high-contrast']), z.record(z.string(), z.unknown())).optional(),
    /**
     * Values for one size class only, over `set` and `schemes` (G-THEME-28: a phone's page ground, larger radii and
     * another active colour). Same names as `set`; an unknown size or token name is refused (`ui.theme.unknown_size`,
     * `ui.theme.unknown_token`), and the contrast pairs are checked per scheme on the sized values.
     */
    sizes: SizeValues.optional(),
    /** `auto`: the client follows the device's light/dark preference (prefers-color-scheme). */
    defaults: z.object({ scheme: z.enum(['auto', 'light', 'dark', 'high-contrast']), density: Density }).strict(),
    assets: BrandAssets.optional(),
  })
  .strict();
export type ThemeOverlay = z.infer<typeof ThemeOverlay>;

/**
 * A pack's design tokens (`packs/<pack>/ui/theme.yaml`): values for core token names, a base and per-scheme values.
 * Order per (scheme, density): core defaults, pack base, the scheme layer (the pack's own values for that scheme, or
 * else the core resolver's), the agency overlay, density. A pack never adds a name (`ui.theme.unknown_token`).
 */
export const PackTheme = z
  .object({
    format: z.literal('theme/1'),
    look: Look.optional(),
    brand: LookBrand.optional(),
    set: z.record(z.string(), z.unknown()),
    schemes: z.partialRecord(z.enum(['light', 'dark', 'high-contrast']), z.record(z.string(), z.unknown())).default({}),
    /** Values for one size class only, over the pack's `set` and `schemes` (G-THEME-28). */
    sizes: SizeValues.default({}),
  })
  .strict();
export type PackTheme = z.infer<typeof PackTheme>;
