// Row actions beyond the inline ones go into an overflow menu (block B2). Shared by the web and native renderers;
// the table keeps deciding which actions a row shows (`show_if`, row flags) before splitting.
import { ROW_ACTIONS_INLINE, TABLE_MAX_ROW_ACTIONS } from '@s4/schema';

/** The inline actions and the overflow ones. A menu of a single action is pointless: it then shows inline. */
export function splitActions<T>(actions: readonly T[], inline: unknown): { inline: T[]; more: T[] } {
  const all = actions.slice(0, TABLE_MAX_ROW_ACTIONS);
  const n = typeof inline === 'number' && Number.isInteger(inline) && inline >= 0 ? inline : ROW_ACTIONS_INLINE;
  if (all.length <= n + 1) return { inline: all, more: [] };
  return { inline: all.slice(0, n), more: all.slice(n) };
}

/** The menu item a key moves to (menu keyboard rules: arrows wrap, Home / End); null for any other key. */
export function menuMove(i: number, key: string, n: number): number | null {
  if (n <= 0) return null;
  if (key === 'ArrowDown') return (i + 1) % n;
  if (key === 'ArrowUp') return (i - 1 + n) % n;
  if (key === 'Home') return 0;
  if (key === 'End') return n - 1;
  return null;
}
