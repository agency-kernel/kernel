// `weekly-grid@1` logic shared by the web and native renderers: the grid's times, the windows of each day, the
// range a selection covers, and the body a new window is created with. Pure, no React.
export type GridFields = { day: string; start: string; end: string };
export type Window = { id: string; day: string; start: number; end: number };

const pad = (n: number) => String(n).padStart(2, '0');
/** Minutes after midnight as `HH:MM` (24 h; 1440 is `24:00`). */
export const hhmm = (m: number) => `${pad(Math.floor(m / 60))}:${pad(m % 60)}`;
/** `HH:MM` back to minutes, or null. */
export function minutesOf(s: string): number | null {
  const m = /^(\d{1,2}):(\d{2})$/.exec(s.trim());
  if (!m) return null;
  const v = Number(m[1]) * 60 + Number(m[2]);
  return Number(m[2]) < 60 && v <= 1440 ? v : null;
}

/** The start minute of every cell from `from` to `to` hours by `step`. */
export function slots(from = 8, to = 20, step = 30): number[] {
  const out: number[] = [];
  for (let m = from * 60; m < to * 60; m += step) out.push(m);
  return out;
}

/** The windows of the rows, by day, sorted by start; rows without a whole window (no id, a day outside `days`,
 *  a non-integer or empty range) are left out. */
export function windowsByDay(rows: Record<string, unknown>[], f: GridFields, days: string[]): Record<string, Window[]> {
  const out: Record<string, Window[]> = Object.fromEntries(days.map((d) => [d, []]));
  for (const r of rows) {
    const day = r[f.day];
    const start = Number(r[f.start]);
    const end = Number(r[f.end]);
    if (r.id === undefined || r.id === null || typeof day !== 'string' || !(day in out)) continue;
    if (!Number.isInteger(start) || !Number.isInteger(end) || start < 0 || end > 1440 || start >= end) continue;
    out[day].push({ id: String(r.id), day, start, end });
  }
  for (const d of days) out[d].sort((a, b) => a.start - b.start);
  return out;
}

/** The window covering the cell starting at `m` (any overlap with [m, m + step)). */
export const covering = (ws: Window[], m: number, step: number) => ws.find((w) => w.start < m + step && w.end > m);

/** The range two picked cells of one day cover (either order), whole cells. */
export const rangeOf = (a: number, b: number, step: number) => ({ start: Math.min(a, b), end: Math.max(a, b) + step });

/** Whether [start, end) overlaps a window of the day. */
export const overlaps = (ws: Window[], start: number, end: number) => ws.some((w) => w.start < end && w.end > start);

/** The create body: the bound fixed values, then the window (typed: minutes as numbers). */
export function createBody(f: GridFields, values: Record<string, string>, day: string, start: number, end: number): Record<string, unknown> {
  const fixed = Object.fromEntries(Object.entries(values).filter(([, v]) => v !== ''));
  return { ...fixed, [f.day]: day, [f.start]: start, [f.end]: end };
}

/** The reader's date, `YYYY-MM-DD` (the `today` binding of create values). */
export function today(d = new Date()): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}
