// The shell's search (Mod+K), the logic: which key opens it, what matches, the hits of the pruned navigation items and
// of each record source, and moving through them. Nothing here decides access: the document carries only the items
// and sources this principal may use, and the rows are what the API returned for that principal.
import type { DocNavItem, DocSearchSource } from '@s4/schema';

/** Most hits shown per group (the pages, each source). */
export const SEARCH_HITS = 5;

export type Hit = { key: string; label: string; details?: string[]; route: string; args: Record<string, string> };
/** A field's value as the reader reads it (an option's label, a date in their language). */
export type Say = (field: string, value: unknown) => string;

type Key = { key: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey?: boolean };
/** Mod+K: Cmd+K on Apple platforms, Ctrl+K elsewhere; never with Alt (a layout's own character). */
export function isSearchKey(e: Key, mac: boolean): boolean {
  if (e.key.toLowerCase() !== 'k' || e.altKey) return false;
  return mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
}
export const isMac = (platform: string) => /mac|iphone|ipad|ipod/i.test(platform);

/** Case and accents do not matter: "ecole" finds "École". */
export const fold = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase().trim();
export const matches = (label: string, text: string) => fold(label).includes(fold(text));

/** The navigation's route items (an outside link is not a page), as hits; their args lose the CEL string quotes. */
export function navHits(items: DocNavItem[], text: string): Hit[] {
  return items
    .filter((i) => i.route && matches(i.label, text))
    .slice(0, SEARCH_HITS)
    .map((i) => ({ key: `nav:${i.id}`, label: i.label, route: i.route!, args: Object.fromEntries(Object.entries(i.args ?? {}).map(([k, v]) => [k, v.replace(/^"|"$/g, '')])) }));
}

/** A source's rows as hits: named by the source's label field, opening its route with the row id; a row without a
 * string id or label is skipped, never shown as an empty line. Beside the name, the source's details that the row
 * holds: the server leaves out what this principal may not read. Only the name is matched. */
export function rowHits(rows: Record<string, unknown>[], s: DocSearchSource, text: string, say: Say = (_, v) => String(v)): Hit[] {
  const out: Hit[] = [];
  for (const r of rows) {
    const id = r.id;
    const label = r[s.label_field];
    if ((typeof id !== 'string' && typeof id !== 'number') || typeof label !== 'string' || !matches(label, text)) continue;
    const held = (s.details ?? []).filter((f) => r[f] !== null && r[f] !== undefined && r[f] !== '' && !(Array.isArray(r[f]) && r[f].length === 0));
    const details = held.map((f) => say(f, r[f])).filter((x) => x && x !== label);
    out.push({ key: `${s.id}:${id}`, label, ...(details.length ? { details } : {}), route: s.route, args: { [s.arg]: String(id) } });
    if (out.length === SEARCH_HITS) break;
  }
  return out;
}

/** The next active hit: arrows wrap around; nothing active with no hits. */
export function moveActive(i: number, delta: number, n: number): number {
  if (n === 0) return -1;
  if (i < 0) return delta > 0 ? 0 : n - 1;
  return (i + delta + n) % n;
}
