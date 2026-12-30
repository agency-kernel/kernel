// `board@1` (k-assign-board-ui): the pure part. A board is columns of cards, each card in one column or in none (the
// "not placed" column, `LEFT`). The server answers two boards at once: what is stored now, and what it proposes, each
// card with why. Here they are read, moved and turned back into what is saved. A frozen column keeps its cards, and a
// fixed card (the one a column was planned for) stays in its column: the server puts it back there.
import { andFilters, type Row } from '@s4/runtime';

/** The column of the cards placed in no other. */
export const LEFT = '';

export type Card = { id: string; why: string | null; fixed?: boolean };
export type Column = { id: string; owner: string | null; frozen: boolean; cards: Card[] };
export type Board = { version: number; columns: Column[]; left: Card[]; truncated: boolean };
/** What the read call answers: the board as stored, and the server's proposal for it. */
export type Placement = { stored: Board; offer: Board };

const text = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);
/** The reason that fixes a card in its column: the pupil the part was planned for. */
export const FIXED_REASON = 'planned_for';

/** A placement answer (`{ version, parts: [{ occurrence_id, provider_id, frozen, now: [id], pupils: [{ party_id,
 *  because }] }], left: [id], truncated }`) read as two boards: `now` is what is stored, `pupils` and `left` what is
 *  proposed. A card in no column of the stored board is not placed. Null for an answer that is not one. */
export function placementOf(j: any): Placement | null {
  if (!j || typeof j !== 'object' || !Number.isInteger(j.version) || !Array.isArray(j.parts)) return null;
  const parts = j.parts.filter((p: any, i: number, all: any[]) => text(p?.occurrence_id) && all.findIndex((q) => q?.occurrence_id === p.occurrence_id) === i);
  const proposed = new Map<string, string>(); // a card's reason in the proposal
  const fixed = new Set<string>();
  const seen = new Set<string>();
  const once = (id: unknown): string | null => {
    const t = text(id);
    if (!t || seen.has(t)) return null;
    seen.add(t);
    return t;
  };
  const columns: Column[] = parts.map((p: any) => {
    const cards: Card[] = [];
    for (const c of Array.isArray(p.pupils) ? p.pupils : []) {
      const id = once(c?.party_id);
      if (!id) continue;
      const why = text(c?.because);
      if (why) proposed.set(id, why);
      if (why === FIXED_REASON) fixed.add(id);
      cards.push({ id, why, ...(why === FIXED_REASON ? { fixed: true } : {}) });
    }
    return { id: p.occurrence_id, owner: text(p.provider_id), frozen: p.frozen === true, cards };
  });
  const left: Card[] = [];
  for (const c of Array.isArray(j.left) ? j.left : []) {
    const id = once(c);
    if (id) left.push({ id, why: null });
  }
  const truncated = j.truncated === true;
  const offer: Board = { version: j.version, columns, left, truncated };
  // the stored board: each part's roster now; whoever the proposal places and no roster holds is not placed
  const placed = new Set<string>();
  const stored: Column[] = parts.map((p: any) => {
    const cards: Card[] = [];
    for (const raw of Array.isArray(p.now) ? p.now : []) {
      const id = text(raw);
      if (!id || placed.has(id)) continue;
      placed.add(id);
      cards.push({ id, why: null, ...(fixed.has(id) ? { fixed: true } : {}) });
    }
    return { id: p.occurrence_id, owner: text(p.provider_id), frozen: p.frozen === true, cards };
  });
  const everyone = [...columns.flatMap((c) => c.cards.map((x) => x.id)), ...left.map((x) => x.id)];
  const unplaced = everyone.filter((id) => !placed.has(id)).map((id) => ({ id, why: null }));
  // a card the server says why of, where the stored board has it where the proposal does, keeps that reason
  const where = new Map(columns.flatMap((c) => c.cards.map((x) => [x.id, c.id] as const)));
  for (const c of stored) for (const x of c.cards) if (where.get(x.id) === c.id) x.why = proposed.get(x.id) ?? null;
  return { stored: { version: j.version, columns: stored, left: unplaced, truncated }, offer };
}

/** The column a card is in: a column's id, `LEFT`, or null when the board has no such card. */
export function columnOf(b: Board, card: string): string | null {
  if (b.left.some((c) => c.id === card)) return LEFT;
  return b.columns.find((c) => c.cards.some((x) => x.id === card))?.id ?? null;
}

/** Where a card may go: every column that is not frozen, and `LEFT`; none for a card in a frozen column or fixed in its own. */
export function targetsOf(b: Board, card: string): string[] {
  const from = columnOf(b, card);
  if (from === null || b.columns.find((c) => c.id === from)?.frozen) return [];
  // the card a column was planned for stays in it: the server would put it back
  if (from !== LEFT && b.columns.find((c) => c.id === from)?.cards.find((x) => x.id === card)?.fixed) return [];
  return [...b.columns.filter((c) => !c.frozen).map((c) => c.id), LEFT];
}

/** The board with `card` moved to the end of column `to` (`LEFT`: placed nowhere). The same board when the card is
 *  not on it, is already there, or the move leaves or enters a frozen column. A moved card loses its reason: it is
 *  the person's choice now, not the proposal's. */
export function move(b: Board, card: string, to: string): Board {
  const from = columnOf(b, card);
  if (from === null || from === to || !targetsOf(b, card).includes(to)) return b;
  const moved: Card = { id: card, why: null };
  const out = (cs: Card[]) => cs.filter((c) => c.id !== card);
  return {
    ...b,
    columns: b.columns.map((c) => (c.id === to ? { ...c, cards: [...out(c.cards), moved] } : c.id === from ? { ...c, cards: out(c.cards) } : c)),
    left: to === LEFT ? [...b.left, moved] : from === LEFT ? out(b.left) : b.left,
  };
}

/** What is saved: the version the person was shown, and every column that is not frozen with its cards, an empty one
 *  too (a column left out keeps its cards at the server). A card placed nowhere is in no column. */
export function saveBody(b: Board): { version: number; parts: { occurrence_id: string; pupils: string[] }[] } {
  return { version: b.version, parts: b.columns.filter((c) => !c.frozen).map((c) => ({ occurrence_id: c.id, pupils: c.cards.map((x) => x.id) })) };
}

/** Whether a board places any card elsewhere than another (the order within a column does not count). */
export function differs(a: Board, b: Board): boolean {
  const where = (x: Board) => {
    const m = new Map<string, string>();
    for (const c of x.columns) for (const k of c.cards) m.set(k.id, c.id);
    for (const k of x.left) m.set(k.id, LEFT);
    return m;
  };
  const [ma, mb] = [where(a), where(b)];
  if (ma.size !== mb.size) return true;
  for (const [k, v] of ma) if (mb.get(k) !== v) return true;
  return false;
}

/** The names of a list's rows by their id (`key`, default `id`): its `label` field, or its fields joined by a space
 *  (a first and a last name); a row with none of them is left out. */
export function namesOf(rows: readonly Row[], label: string | readonly string[], key = 'id'): Map<string, string> {
  const fields = typeof label === 'string' ? [label] : label;
  const m = new Map<string, string>();
  for (const r of rows) {
    const id = (r as any)[key];
    const name = fields.map((f) => (r as any)[f]).filter((v) => typeof v === 'string' && v).join(' ');
    if (typeof id === 'string' && name) m.set(id, name);
  }
  return m;
}

/** Who a board shows: the owners of its columns and its cards, in what is stored and in what is proposed. */
export function shownIds(p: Placement | null): { owners: string[]; cards: string[] } {
  const owners = new Set<string>();
  const cards = new Set<string>();
  for (const b of p ? [p.stored, p.offer] : []) {
    for (const c of b.columns) {
      if (c.owner) owners.add(c.owner);
      for (const x of c.cards) cards.add(x.id);
    }
    for (const x of b.left) cards.add(x.id);
  }
  return { owners: [...owners].sort(), cards: [...cards].sort() };
}

/** The rows of a names list for the ids a board shows, and only those (rev7 #429, 6): by parts of `size`, each read
 *  page by page until it ends, under the list's own filter, so a list longer than one page is named beyond it. A
 *  server that takes fewer values a filter says how many (`filter.too_many_values`, `max`): the parts shrink to it.
 *  Any other failure keeps what was read, and says so (`failed`): the others read "Unnamed". */
export async function readNames(
  query: (args: Record<string, string>) => Promise<{ rows?: readonly Row[] | null; total?: number; error?: { code: string; params?: Record<string, string> } }>,
  args: Record<string, string>,
  ids: readonly string[],
  key = 'id',
  size = 50,
): Promise<{ rows: Row[]; failed: boolean }> {
  const out: Row[] = [];
  let failed = false;
  try {
    for (let i = 0; i < ids.length; ) {
      const part = ids.slice(i, i + size);
      const filter = andFilters(args.filter, JSON.stringify({ field: key, op: 'in', values: part }));
      let smaller = false;
      // a key may have more than one row (a person with several accounts): pages are read to the list's end, its
      // `total` when the answer gives it, else a page that comes back empty; a page that brings no row not read
      // before (a server that does not move with `offset`) ends the part, said as a failure
      const seen = new Set<string>();
      for (let offset = 0; ; ) {
        const r = await query({ ...args, filter, limit: String(part.length), offset: String(offset) });
        if (r.error) {
          const max = Number(r.error.params?.max);
          if (r.error.code === 'filter.too_many_values' && Number.isInteger(max) && max >= 1 && max < part.length) [size, smaller] = [max, true];
          else failed = true;
          break;
        }
        const rows = r.rows ?? [];
        if (!rows.length) break;
        const fresh = rows.filter((x) => !seen.has(JSON.stringify(x.id ?? x)));
        if (!fresh.length) {
          failed = true;
          break;
        }
        for (const x of fresh) seen.add(JSON.stringify(x.id ?? x));
        out.push(...fresh);
        offset += rows.length;
        if (typeof r.total === 'number' && offset >= r.total) break;
      }
      if (!smaller) i += part.length;
    }
  } catch {
    failed = true;
  }
  return { rows: out, failed };
}
