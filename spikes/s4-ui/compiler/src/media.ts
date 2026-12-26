// A pack's media files (G-PCB-9): the images and videos a pack ships in its `media/` folder, which rows address as
// `asset:<path>` (kernel D11's `https_or_asset` format). The renderers load `asset:<path>` from `assets/<path>`
// relative to the app (media@1 `allowedUrl`, media-card@1 `asset_base: assets/`), so the build copies each file of
// `<pack>/media/` to `<out>/assets/<path>`, next to the app's own bundles (same origin: the CSP stays 'self').
//
// A file is copied only when its path, as a row would address it, is a valid `asset:` path (`[a-z0-9_-]` names joined
// by single dots and slashes, the renderers' own rule), its extension is a media type (so it can never take the name
// of a bundle the app build writes under assets/, nor be served as script or page), and its real path (symlinks
// resolved) is a plain file inside the pack's real `media/` folder. Anything else is refused: the build stops on it.
import { copyFileSync, mkdirSync, readdirSync, realpathSync, statSync } from 'node:fs';
import { dirname, join, sep } from 'node:path';
import { MEDIA_ADDRESS } from '@s4/schema';

/** The media types a pack may ship: images, video, audio and caption tracks. Never script, style, page or SVG. */
export const MEDIA_EXTENSIONS: readonly string[] = ['avif', 'gif', 'jpeg', 'jpg', 'm4a', 'mp3', 'mp4', 'ogg', 'png', 'vtt', 'webm', 'webp'];
/** The most files one pack's media folder may hold (a guard against copying a wrong folder). */
export const MEDIA_MAX_FILES = 2000;
/** The most bytes one pack's media may take: the server reads the whole app into memory and refuses past 256 MiB. */
export const MEDIA_MAX_BYTES = 128 * 1024 * 1024;

/** Whether `rel` (slash-separated, relative to `media/`) is a path a row may address and a media type. */
export function mediaPathOk(rel: string): boolean {
  const ext = rel.slice(rel.lastIndexOf('.') + 1);
  return rel.includes('.') && MEDIA_ADDRESS.test(`asset:${rel}`) && MEDIA_EXTENSIONS.includes(ext);
}

/** Every entry under `dir`, relative and slash-separated, sorted (directories walked, symlinks not followed). */
function walk(dir: string, prefix = ''): string[] {
  const out: string[] = [];
  for (const e of readdirSync(dir, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
    const rel = prefix ? `${prefix}/${e.name}` : e.name;
    if (e.isDirectory()) out.push(...walk(join(dir, e.name), rel));
    else out.push(rel);
  }
  return out;
}

export type MediaCopy = { copied: string[]; refused: string[] };

/**
 * The packs whose media a tenant's app ships (G-PCB-12), in the order they are copied: the blueprint pack, then the
 * `theme_pack` when it is another one, each once. Neither wins on a path both ship: the second is refused (copyPackMedia).
 */
export function mediaPacks(files: { pack: { id: string; root?: string } | null; themePack?: { id: string; root: string } | null }): { id: string; root: string }[] {
  const out: { id: string; root: string }[] = [];
  if (files.pack?.root) out.push({ id: files.pack.id, root: files.pack.root });
  if (files.themePack && !out.some((p) => p.id === files.themePack!.id)) out.push(files.themePack);
  return out;
}

/**
 * Copies the files of `mediaDir` (a pack's `media/`) to `<out>/assets/`. `taken` maps an asset path already written
 * by another pack of the same build to that pack: the same path from a second pack is refused, never overwritten.
 * Returns the paths copied and the refusals (`<path>: <why>`); nothing is copied for a refused file.
 */
export function copyPackMedia(pack: string, mediaDir: string, out: string, taken: Map<string, string> = new Map()): MediaCopy {
  const copied: string[] = [];
  const refused: string[] = [];
  let root: string;
  try {
    root = realpathSync(mediaDir);
    if (!statSync(root).isDirectory()) return { copied, refused: ['media: not a folder'] };
  } catch {
    return { copied, refused };
  }
  let bytes = 0;
  const files = walk(root);
  if (files.length > MEDIA_MAX_FILES) return { copied, refused: [`media: ${files.length} files, at most ${MEDIA_MAX_FILES}`] };
  for (const rel of files) {
    if (!mediaPathOk(rel)) {
      refused.push(`${rel}: not an asset path of a media type`);
      continue;
    }
    const src = join(root, ...rel.split('/'));
    let real = '';
    try {
      real = realpathSync(src);
    } catch {
      // a link to nothing
    }
    if (!real.startsWith(root + sep) || !statSync(real).isFile()) {
      refused.push(`${rel}: not a file inside the pack's media folder`);
      continue;
    }
    bytes += statSync(real).size;
    if (bytes > MEDIA_MAX_BYTES) {
      refused.push(`${rel}: the pack's media pass ${MEDIA_MAX_BYTES} bytes`);
      continue;
    }
    const other = taken.get(rel);
    if (other !== undefined && other !== pack) {
      refused.push(`${rel}: also shipped by pack ${other}`);
      continue;
    }
    taken.set(rel, pack);
    const dest = join(out, 'assets', ...rel.split('/'));
    mkdirSync(dirname(dest), { recursive: true });
    copyFileSync(real, dest);
    copied.push(rel);
  }
  return { copied, refused };
}
