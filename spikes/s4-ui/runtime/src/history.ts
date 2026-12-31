// The old and new values of a record's history (fx-scr-timeline), as the web and native blocks write them. The server
// sends them (`changes`) only to the roles the agency lists, and only of fields the reader sees on the record. A
// reference comes as an id: its name is read as the reader, and an id is never shown.
import type { EntityMeta } from './records.ts';

export type FieldChange = { field: string; from: unknown; to: unknown };
type Entry = { changes?: FieldChange[]; from_state?: string | null; to_state?: string | null };
/** The most names one history asks for: the newest entries' first. */
export const NAMES_MAX = 40;

const items = (v: unknown): unknown[] => (Array.isArray(v) ? v : v === null || v === undefined ? [] : [v]);
const refOf = (meta: EntityMeta | null, field: string) => meta?.fields.find((f) => f.name === field)?.ref ?? null;
export const nameKey = (entity: string, id: unknown) => `${entity}/${String(id)}`;

/** The changes an entry shows: not the state's, when the entry already says it. */
export function shownChanges(e: Entry, meta: EntityMeta | null): FieldChange[] {
  const said = !!e.from_state && !!e.to_state && e.from_state !== e.to_state;
  return (e.changes ?? []).filter((c) => !(said && c.field === meta?.status_field));
}

/** The records whose names the entries need, each once. */
export function namesNeeded(entries: Entry[], meta: EntityMeta | null): string[] {
  const out = new Set<string>();
  for (const e of entries)
    for (const c of shownChanges(e, meta)) {
      const entity = refOf(meta, c.field);
      if (entity) for (const id of [...items(c.from), ...items(c.to)]) out.add(nameKey(entity, id));
    }
  return [...out].slice(0, NAMES_MAX);
}

/** The format of a kept value: a date with its year (the short `date` leaves it out, and a year may be all that changed), a timestamp with its time. */
export function changeFormat(field: string, meta: EntityMeta | null): string | undefined {
  const type = meta?.fields.find((f) => f.name === field)?.type;
  return type === 'date' ? 'date-numeric' : type === 'timestamp' ? 'datetime' : undefined;
}

/** A kept value in words: a reference by its name (`hidden` when it has none to show), else as the page's own fields. */
export function changeText(meta: EntityMeta | null, c: FieldChange, side: 'from' | 'to', names: Record<string, string | null>, word: (field: string, v: unknown) => string, hidden: string): string {
  const v = c[side];
  if (!items(v).length) return '—';
  const entity = refOf(meta, c.field);
  return entity ? items(v).map((id) => names[nameKey(entity, id)] || hidden).join(', ') : word(c.field, v);
}
