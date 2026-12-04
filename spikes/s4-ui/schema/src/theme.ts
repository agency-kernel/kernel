// The agency's theme overlay and a pack's design tokens.
import { z } from 'zod';
import { Density } from './common.ts';
import { AssetRef } from './refs.ts';

/** One image, or one per scheme (a light and a dark logo). */
const SchemeAsset = z.union([AssetRef, z.partialRecord(z.enum(['light', 'dark', 'high-contrast']), AssetRef)]);
/** The brand's files (paths inside the pack or tenant directory): copied by the build, referenced by the shell. */
export const BrandAssets = z
  .object({
    logo: z.object({ full: SchemeAsset.optional(), mark: SchemeAsset.optional(), icon: SchemeAsset.optional() }).strict().optional(),
    favicon: AssetRef.optional(),
  })
  .strict();

export const ThemeOverlay = z
  .object({
    format: z.literal('ui/1'),
    extends: z.string().optional(),
    set: z.record(z.string(), z.unknown()),
    /**
     * Values for one scheme only, over `set` (a brand colour lighter in dark, a field fill per scheme). Same names as
     * `set`; an unknown scheme or token name is refused (`ui.theme.unknown_scheme`, `ui.theme.unknown_token`).
     */
    schemes: z.partialRecord(z.enum(['light', 'dark', 'high-contrast']), z.record(z.string(), z.unknown())).optional(),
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
    set: z.record(z.string(), z.unknown()),
    schemes: z.partialRecord(z.enum(['light', 'dark', 'high-contrast']), z.record(z.string(), z.unknown())).default({}),
  })
  .strict();
export type PackTheme = z.infer<typeof PackTheme>;
