// k-dashboard-personal: how a personal grid is arranged, the same on web and native. The document holds the tiles the
// reader sees, which of them may be hidden, the spans of the sizes and the standard of the reader's role. The person's
// own layout is a preference (`dashboard.<route>.<grid>`): a short list of [tile, size, shown]. It can only order, size
// or hide the tiles the document holds; a kept tile that is not there is ignored, a new tile shows where the standard
// puts it, and a tile that may not be hidden always shows.
import type { DocPersonal, TileSize } from '@s4/schema';

export type Tile = { id: string; size: TileSize | null; shown: boolean };

/** The preference key of a personal grid, in the kept keys' alphabet (lower-case letters, digits, `_`, `-`, `.`);
 *  none when the route or the id has nothing of it. */
export function dashboardKey(route: string, id: string): string | null {
  const part = (s: string) => s.toLowerCase().replace(/[^a-z0-9_.-]+/g, '_').replace(/^[._-]+|[._-]+$/g, '');
  const r = part(route);
  const i = part(id);
  return r && i ? `dashboard.${r}.${i}` : null;
}

const SIZE_CODE: Record<TileSize, string> = { small: 's', medium: 'm', large: 'l' };
const CODE_SIZE = Object.fromEntries(Object.entries(SIZE_CODE).map(([k, v]) => [v, k])) as Record<string, TileSize>;

/** A kept layout as the preference keeps it: `[["id","m",1],...]` ('' for the tile's own size, 0 for hidden). */
export function encodeLayout(tiles: Tile[]): string {
  return JSON.stringify(tiles.map((t) => [t.id, t.size ? SIZE_CODE[t.size] : '', t.shown ? 1 : 0]));
}

/** A kept layout read back; null when there is none or it is not one (a hand-made or older value is dropped). */
export function decodeLayout(v: string | null | undefined): Tile[] | null {
  if (!v) return null;
  try {
    const j = JSON.parse(v);
    if (!Array.isArray(j)) return null;
    const out: Tile[] = [];
    for (const e of j) {
      if (!Array.isArray(e) || typeof e[0] !== 'string') return null;
      // one of the three codes only: a name every object has (`toString`) is no size
      out.push({ id: e[0], size: typeof e[1] === 'string' && Object.hasOwn(CODE_SIZE, e[1]) ? CODE_SIZE[e[1]] : null, shown: e[2] !== 0 });
    }
    return out;
  } catch {
    return null;
  }
}

/** The standard layout over the document's tiles (`ids`, in the page's order): the role's standard first, in its
 *  order and sizes, then the tiles it leaves out, hidden; without a standard, the page's order, all shown. */
export function standardLayout(ids: string[], p: DocPersonal): Tile[] {
  if (!p.standard) return ids.map((id) => ({ id, size: null, shown: true }));
  const has = new Set(ids);
  const listed = p.standard.filter((t) => has.has(t.id)).map((t) => ({ id: t.id, size: t.size ?? null, shown: true }));
  const named = new Set(listed.map((t) => t.id));
  const hideable = new Set(p.hideable);
  // a tile the standard leaves out starts hidden, unless it may not be hidden (the compiler refuses that page)
  return [...listed, ...ids.filter((id) => !named.has(id)).map((id) => ({ id, size: null, shown: !hideable.has(id) }))];
}

/** What the reader sees: their kept layout over the document's tiles, else the standard. A kept tile the document does
 *  not hold is ignored; a tile it holds but the kept layout does not name comes in where the standard puts it; a tile
 *  that may not be hidden shows. */
export function arrange(ids: string[], p: DocPersonal, kept: Tile[] | null): Tile[] {
  const std = standardLayout(ids, p);
  if (!kept) return std;
  const has = new Set(ids);
  const hideable = new Set(p.hideable);
  const seen = new Set<string>();
  const out: Tile[] = [];
  for (const t of kept) {
    if (!has.has(t.id) || seen.has(t.id)) continue;
    seen.add(t.id);
    out.push({ id: t.id, size: t.size, shown: t.shown || !hideable.has(t.id) });
  }
  // a tile new since the person arranged theirs: after the tile the standard puts before it
  std.forEach((t, i) => {
    if (seen.has(t.id)) return;
    const before = std.slice(0, i).reverse().find((b) => seen.has(b.id));
    const at = before ? out.findIndex((o) => o.id === before.id) + 1 : 0;
    out.splice(at, 0, t);
    seen.add(t.id);
  });
  return out;
}

/** One tile moved by `by` places among the tiles that show (earlier < 0, later > 0): it steps over a hidden tile, or
 *  one this size does not hold (`shows`), so each move is one the person sees. */
export function shiftTile(tiles: Tile[], id: string, by: number, shows: (t: Tile) => boolean = (t) => t.shown): Tile[] {
  let out = tiles;
  for (let n = 0; n < Math.abs(by); n++) {
    const i = out.findIndex((t) => t.id === id);
    if (i < 0) return out;
    const d = by < 0 ? -1 : 1;
    let j = i + d;
    while (j >= 0 && j < out.length && !shows(out[j])) j += d;
    if (j < 0 || j >= out.length) return out;
    const next = out.slice();
    const [t] = next.splice(i, 1);
    const at = next.indexOf(out[j]);
    next.splice(d < 0 ? at : at + 1, 0, t);
    out = next;
  }
  return out;
}

/** One tile put where another is (a drop): it takes that tile's place. */
export function dropTile(tiles: Tile[], id: string, onto: string): Tile[] {
  const i = tiles.findIndex((t) => t.id === id);
  const j = tiles.findIndex((t) => t.id === onto);
  if (i < 0 || j < 0 || i === j) return tiles;
  const out = tiles.slice();
  const [t] = out.splice(i, 1);
  out.splice(j, 0, t);
  return out;
}

/** `tiles` with each entry of `kept` they do not name put back after the kept entry before it: a layout saved on one
 *  size keeps what was arranged for the tiles another size holds (reading ignores them where they are not). */
export function keepOthers(tiles: Tile[], kept: Tile[] | null): Tile[] {
  if (!kept) return tiles;
  const out = tiles.slice();
  const seen = new Set(out.map((t) => t.id));
  kept.forEach((t, i) => {
    if (seen.has(t.id)) return;
    const before = kept.slice(0, i).reverse().find((b) => seen.has(b.id));
    const after = before ? out.findIndex((o) => o.id === before.id) + 1 : 0;
    out.splice(after, 0, t);
    seen.add(t.id);
  });
  return out;
}

/** A tile's span: its chosen size's, else its own. */
export function tileSpan(t: Tile, own: number, p: DocPersonal): number {
  return t.size ? p.spans[t.size] : own;
}

/** Whether two layouts are the same (Save is offered only when there is a change). */
export function sameLayout(a: Tile[], b: Tile[]): boolean {
  return encodeLayout(a) === encodeLayout(b);
}
