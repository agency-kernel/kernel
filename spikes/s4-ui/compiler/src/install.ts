// The installable phone app (f-phone-app, spike spikes/phone-app): each tenant's web app manifest, written next to its
// theme as `theme/<tenant>/app.webmanifest` with two PNG icons. The shell links it for the tenant it shows
// (web/src/install.ts), so a fixture build with many tenants and a product build with one take the same path.
// Everything comes from the tenant's config: the name from tenant.yaml, the colours from its light theme, the brand's
// icon (or mark, or favicon) as the scalable icon. The PNGs (192 and 512 px, what browsers ask for, and the
// home-screen icon iOS reads) are plain squares in the brand's primary colour, encoded here so the build needs no image
// library and the repository holds no binary.
import { deflateSync } from 'node:zlib';

/** The manifest's own folder is `theme/<tenant>/`: the app is two folders up. */
const APP = '../../';
export const MANIFEST = 'app.webmanifest';
export const ICON_SIZES = [192, 512] as const;

export type InstallInput = {
  tenant: string;
  name: string;
  theme: Record<string, unknown>; // a compiled light theme (`light-comfortable.json`)
  brandIcon?: string; // a path under the app (`brand/<tenant>/assets/...`), as brand.json names it
};

const CSS_HEX = /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i;

/** `#rgb` or `#rrggbb` as bytes; anything else (an rgb() or a gradient a theme may give) is null. */
export function hexRgb(v: unknown): [number, number, number] | null {
  if (typeof v !== 'string' || !CSS_HEX.test(v.trim())) return null;
  let h = v.trim().slice(1);
  if (h.length === 3) h = [...h].map((c) => c + c).join('');
  return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as [number, number, number];
}

/** The tenant's manifest. The start address names the tenant, so a launch from the home screen opens its app. */
export function manifestFor(input: InstallInput): Record<string, unknown> {
  const primary = input.theme['color.brand.primary'];
  const surface = input.theme['color.surface.base'];
  const icons: Record<string, string>[] = ICON_SIZES.map((s) => ({ src: iconName(s), sizes: `${s}x${s}`, type: 'image/png', purpose: 'any' }));
  if (input.brandIcon?.endsWith('.svg')) icons.push({ src: `${APP}${input.brandIcon}`, sizes: 'any', type: 'image/svg+xml', purpose: 'any' });
  return {
    id: `${APP}?tenant=${encodeURIComponent(input.tenant)}`,
    name: input.name,
    short_name: input.name,
    start_url: `${APP}?tenant=${encodeURIComponent(input.tenant)}`,
    scope: APP,
    display: 'standalone',
    ...(typeof primary === 'string' ? { theme_color: primary } : {}),
    ...(typeof surface === 'string' ? { background_color: surface } : {}),
    icons,
  };
}

export function iconName(size: number): string {
  return `app-icon-${size}.png`;
}

/** A square PNG of one colour (8-bit RGB, no interlace). */
export function squarePng(size: number, rgb: [number, number, number]): Buffer {
  const chunk = (type: string, data: Buffer) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const body = Buffer.concat([Buffer.from(type, 'ascii'), data]);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(body));
    return Buffer.concat([len, body, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // truecolour
  const row = Buffer.alloc(1 + size * 3); // filter byte 0, then the pixels
  for (let x = 0; x < size; x++) row.set(rgb, 1 + x * 3);
  const pixels = deflateSync(Buffer.concat(Array.from({ length: size }, () => row)));
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk('IHDR', ihdr), chunk('IDAT', pixels), chunk('IEND', Buffer.alloc(0))]);
}

const CRC_TABLE = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function crc32(b: Buffer): number {
  let c = 0xffffffff;
  for (const x of b) c = CRC_TABLE[(c ^ x) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

/** The files to write under `theme/<tenant>/`: the manifest and its PNG icons (neutral grey without a hex primary). */
export function installFiles(input: InstallInput): Record<string, string | Buffer> {
  const rgb = hexRgb(input.theme['color.brand.primary']) ?? [96, 96, 96];
  return {
    [MANIFEST]: `${JSON.stringify(manifestFor(input), null, 2)}\n`,
    ...Object.fromEntries(ICON_SIZES.map((s) => [iconName(s), squarePng(s, rgb)])),
  };
}
