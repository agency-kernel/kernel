// G40: `page-header@1`'s title with its placeholders filled from the bound row (web and native draw the same text).
import { getPath, interpolate } from './core.ts';
import type { Row } from './api.ts';

/** The title with every placeholder of `title_from.params` filled from `row`; the fallback while the row is absent,
 *  any of its values is empty, or the binding was pruned for this principal (a greeting never shows a raw
 *  `{first_name}` or "Hello, !"). Without `title_from` the fallback shows: compile prunes a binding this principal may
 *  not read, and the validator refuses a fallback written without one (`ui.page_header.title_fallback_unbound`). */
export function headerTitle(p: { title: string; title_from?: { params: Record<string, string> }; title_fallback?: string }, row: Row | undefined): string {
  if (!p.title_from) return p.title_fallback ?? p.title;
  const params: Record<string, string> = {};
  for (const [name, field] of Object.entries(p.title_from.params)) {
    const v = row ? getPath(row, field) : undefined;
    if (v === undefined || v === null || String(v).trim() === '') return p.title_fallback ?? p.title;
    params[name] = String(v);
  }
  return interpolate(p.title, params);
}
