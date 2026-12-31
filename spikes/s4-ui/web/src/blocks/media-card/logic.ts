// `media-card@1` logic, shared by the web and native renderers and the unit tests: which address a card may load (an
// https URL on a listed host, or a pack asset under the asset base), and the rows as cards. No I/O here.
import { fileOf } from '@s4/runtime';

export type MediaFields = { url: string; caption: string; picture?: string; kind?: string; status?: string };
/** `picture`: the digest of the row's uploaded picture, shown in place of an address. `empty`: it has neither. */
export type Card = { id: string; caption: string; src: string | null; picture: string | null; empty: boolean; video: boolean; status: string | null };

const ASSET_PATH = /^(?!\/)(?!.*\.\.)[a-z0-9_./-]+$/;

/**
 * The address to load for a stored one, or null: an `https:` URL with no user info (no `@` anywhere), no port other
 * than the default (443: the URL parser drops it, so `host:443` is the same origin) and a
 * host the block lists (one trailing dot dropped before comparing: `host.` resolves like `host`), or `asset:<path>`
 * with a plain path (`[a-z0-9_./-]`, no `..`, no leading `/`) under `assetBase`. Anything else loads nothing.
 */
export function loadable(url: unknown, hosts: readonly string[], assetBase: string | undefined): string | null {
  if (typeof url !== 'string' || url.length > 2000) return null;
  if (url.startsWith('asset:')) {
    const path = url.slice('asset:'.length);
    return assetBase !== undefined && ASSET_PATH.test(path) ? `${assetBase}${path}` : null;
  }
  if (!url.startsWith('https://') || url.includes('@') || url.includes('\\')) return null;
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return null;
  }
  if (u.protocol !== 'https:' || u.port !== '' || u.username !== '' || u.password !== '') return null;
  const host = u.hostname.replace(/\.$/, '');
  return hosts.includes(host) ? u.href : null;
}

/** Rows with a string id as cards; `videoKinds` are the kind field's values that are videos. */
export function cardsOf(rows: Record<string, unknown>[], f: MediaFields, opts: { hosts?: string[]; assetBase?: string; videoKinds?: string[] }): Card[] {
  const videoKinds = opts.videoKinds ?? ['video'];
  return rows
    .filter((r) => typeof r.id === 'string')
    .map((r) => {
      const video = !!f.kind && videoKinds.includes(String(r[f.kind] ?? ''));
      const addressed = r[f.url] != null && r[f.url] !== '';
      const file = f.picture && !video && !addressed ? fileOf(r[f.picture]) : null;
      return {
        id: r.id as string,
        caption: r[f.caption] == null ? '' : String(r[f.caption]),
        src: loadable(r[f.url], opts.hosts ?? [], opts.assetBase),
        picture: file ? file.sha256 : null,
        empty: !addressed && !file,
        video,
        status: f.status && r[f.status] != null ? String(r[f.status]) : null,
      };
    });
}
