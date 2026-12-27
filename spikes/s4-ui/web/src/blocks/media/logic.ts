// `media@1` logic shared by both renderers: which URLs may open (a declared host over https, or a pack asset path)
// and the cards a list of rows becomes. Pure.
import { localOrIp, MEDIA_ADDRESS } from '@s4/schema';

export type MediaFields = { url: string; title: string; description?: string; thumbnail?: string };
export type MediaCard = { id: string; title: string; description?: string; href: string | null; thumb: string | null };

/** The URL to open or load, or null when it may not be (D11 media address rules): it matches kernel D11's
 *  `https_or_asset` format (`MEDIA_ADDRESS`: https with a DNS host whose last label starts with a letter, no port,
 *  user info, `@` or trailing dot; or an `asset:` path of `[a-z0-9_-]` names, served under the app's `assets/`), is
 *  no IP literal or localhost (`localOrIp`, shared with the build check of declared hosts), and its host is one the
 *  block declares (exact name). */
export function allowedUrl(v: unknown, hosts: readonly string[]): string | null {
  if (typeof v !== 'string' || v.length > 2000) return null;
  if (!MEDIA_ADDRESS.test(v)) return null;
  if (v.startsWith('asset:')) return `assets/${v.slice('asset:'.length)}`;
  let u: URL;
  try {
    u = new URL(v);
  } catch {
    return null;
  }
  if (localOrIp(u.hostname)) return null;
  return hosts.includes(u.hostname) ? u.href : null;
}

/** The cards of the rows: a title always (else the row is left out); link and thumbnail only where allowed. */
export function cardsOf(rows: Record<string, unknown>[], f: MediaFields, hosts: readonly string[]): MediaCard[] {
  const out: MediaCard[] = [];
  rows.forEach((r, i) => {
    const title = r[f.title];
    if (typeof title !== 'string' || title === '') return;
    const d = f.description ? r[f.description] : undefined;
    out.push({
      id: r.id === undefined || r.id === null ? String(i) : String(r.id),
      title,
      ...(typeof d === 'string' && d ? { description: d } : {}),
      href: allowedUrl(r[f.url], hosts),
      thumb: f.thumbnail ? allowedUrl(r[f.thumbnail], hosts) : null,
    });
  });
  return out;
}

/** The narrowest a card is before a column is dropped, as styles.css has it (tested). */
export const CARD_MIN = { cards: 280, gallery: 160 };
/** As many equal columns as fit, at least one: the web's auto-fill grid, for a renderer without one. */
export function columnsOf(width: number, variant: keyof typeof CARD_MIN, gap: number): { count: number; width: number } {
  const count = Math.max(1, Math.floor((width + gap) / (CARD_MIN[variant] + gap)));
  return { count, width: Math.floor((width - gap * (count - 1)) / count) };
}
