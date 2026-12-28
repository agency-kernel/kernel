// What a block inside a repeat reads of its row, and what a form there shows of its own write (ADR 033 decision 23).
import { REPEAT_ITEM } from '@s4/schema';
import type { QueryResult, Row } from './api.ts';

/** The row a form stands for inside a repeat, or null. */
export const repeatItem = (scope: Record<string, unknown>): Row | null => (scope[REPEAT_ITEM] as Row | undefined) ?? null;

/** Ids on the page of a block a repeat draws once per row: the node's, with the row's inside a repeat. */
export function domId(node: string, scope: Record<string, unknown>): string {
  const id = repeatItem(scope)?.id;
  return id == null ? node : `${node}-${String(id)}`;
}

/** What a form in a repeat says of its own write: saved, or holding input that is not (never sent, refused, or changed
 *  since). Nothing while untouched. */
export function savedText(inRepeat: boolean, saved: boolean, touched: boolean, submitted: boolean): 'form.saved' | 'form.not_saved' | null {
  if (!inRepeat) return null;
  if (saved) return 'form.saved';
  return touched || submitted ? 'form.not_saved' : null;
}

/** Whether a form that makes a record per row is locked: while its write is on its way, and for good once the record is
 *  made, since sending it again would make a second one. A refused write opens it again. Any other form is never locked. */
export type OnceWrite = 'ready' | 'sending' | 'made';
export const createLocked = (scope: Record<string, unknown>, mode: unknown, write: OnceWrite): boolean => repeatItem(scope) !== null && mode === 'create' && write !== 'ready';

export type RepeatNode = { id: string; source: string; max: number; template: unknown };
/** What a page's repeats hold during one visit: the last rows read per data entry, the rows drawn per repeat of forms. */
export type HeldRows = { visit: string; rows: Record<string, Row[]>; forms: Record<string, Row[]> };

const holdsForm = (n: any): boolean => (Array.isArray(n) ? n.some(holdsForm) : !!n && typeof n === 'object' && ((typeof n.block === 'string' && n.block.startsWith('form@')) || Object.values(n).some(holdsForm)));

/** The rows a repeat draws, each with its key: the record, not the position. Every write reads the page again: until
 *  the answer is there, and when it fails, a repeat keeps the rows it has. A repeat of forms also keeps every form it
 *  drew, in its place, whatever the new list holds, its order or its `max`: a save never takes away what was typed in
 *  another form, nor that a form was saved. Another visit (page, parameters, agency) starts afresh. */
export function drawnRows(held: HeldRows, visit: string, node: RepeatNode, now: QueryResult | undefined, loading: boolean): { key: string; row: Row }[] {
  if (held.visit !== visit) Object.assign(held, { visit, rows: {}, forms: {} });
  if (now && !now.error && !loading) held.rows[node.source] = now.rows;
  const known = held.rows[node.source];
  let rows = (known ?? now?.rows ?? []).slice(0, node.max);
  if (known && holdsForm(node.template)) {
    const read = new Map(known.map((r) => [r.id, r]));
    const before = held.forms[node.id] ?? [];
    const kept = before.map((r) => read.get(r.id) ?? r);
    const drawn = new Set(before.map((r) => r.id));
    rows = held.forms[node.id] = [...kept, ...known.filter((r) => !drawn.has(r.id)).slice(0, Math.max(0, node.max - kept.length))];
  }
  return rows.map((row, i) => ({ key: row.id == null ? `#${i}` : String(row.id), row }));
}
