// File fields (ADR 031): a record's value is `{ name, type, size, sha256 }` or null; the bytes travel apart, through
// `/v1/files/{entity}/{id}/{field}` (raw bytes up with the name in `?name=`, an attachment down, DELETE to empty
// the field). Shared by the web and native clients.

/** A file field's value, as the record holds it. */
export type FileValue = { name: string; type: string; size: number; sha256: string };

/** The value if it is one (an object with a name and a size), else null. */
export function fileOf(v: unknown): FileValue | null {
  if (!v || typeof v !== 'object') return null;
  const o = v as Record<string, unknown>;
  if (typeof o.name !== 'string' || typeof o.size !== 'number') return null;
  return { name: o.name, type: String(o.type ?? ''), size: o.size, sha256: String(o.sha256 ?? '') };
}

/** A size in the locale: bytes under 1 KiB, else KB or MB with one decimal at most (1 KB = 1024 bytes). */
export function fileSize(n: number, locale: string): string {
  const fmt = (x: number, unit: string) => `${new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(x)} ${unit}`;
  if (n < 1024) return fmt(n, 'B');
  if (n < 1024 * 1024) return fmt(n / 1024, 'KB');
  return fmt(n / (1024 * 1024), 'MB');
}

/** What a list cell or a detail field shows: the name and the size, or nothing for an empty field. */
export function fileText(v: unknown, locale: string): string | null {
  const f = fileOf(v);
  return f ? `${f.name} · ${fileSize(f.size, locale)}` : null;
}

/** The file route of one field, every part encoded (an id or field name never adds a path segment). */
export function filePath(entity: string, id: string, field: string): string {
  return `/v1/files/${encodeURIComponent(entity)}/${encodeURIComponent(id)}/${encodeURIComponent(field)}`;
}

/** The name of a list's exported file: what it lists, the tab it is on and the reader's day, `Learners - Active -
 *  2027-01-04.csv`. A character a file system refuses reads as a dash. */
export function exportName(title: string, tab: string | undefined, now: Date): string {
  const two = (n: number) => String(n).padStart(2, '0');
  const day = `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
  const safe = (s: string) => s.replace(/[\\/:*?"<>|\u0000-\u001f]+/g, '-').trim().slice(0, 80);
  return `${[title, tab ?? '', day].map(safe).filter(Boolean).join(' - ')}.csv`;
}
