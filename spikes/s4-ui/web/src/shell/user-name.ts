// G-PCC-PW10: the user menu's trigger names the signed-in person: a field of the first row of the menu's `name_from`
// list query (the person's own record), and its initials. No row, no field or a refused read: no name, the icon alone.
import { useEffect, useState } from 'react';
import type { DocUserMenu } from '@s4/schema';
import type { BadgeApi } from './nav-badge.ts';

/** The first row's field (a query result's `rows`), trimmed, when it is text; none on a refused read. */
export function nameOf(read: unknown, field: string): string | undefined {
  const r = read as { rows?: unknown[]; error?: unknown } | null;
  if (!r || r.error) return undefined;
  const row = r.rows?.[0] as Record<string, unknown> | undefined;
  const v = row?.[field];
  return typeof v === 'string' && v.trim() ? v.trim() : undefined;
}

/** Up to two initials: of the first and the last word ("Ann Marie Doe" gives "AD"), upper case. */
export function initials(name: string): string {
  const words = name.split(/\s+/).filter(Boolean);
  const first = (w: string | undefined) => (w ? Array.from(w)[0].toLocaleUpperCase() : '');
  return words.length > 1 ? first(words[0]) + first(words[words.length - 1]) : first(words[0]);
}

/** The name, read once per page (`tick`). */
export function useUserName(api: BadgeApi | undefined, from: DocUserMenu['name_from'], tick: unknown): string | undefined {
  const [name, setName] = useState<string | undefined>(undefined);
  useEffect(() => {
    let on = true;
    if (!from || !api) return setName(undefined);
    Promise.resolve(api.query(from.query, { limit: '1' }))
      .then((r) => on && setName(nameOf(r, from.field)))
      .catch(() => on && setName(undefined));
    return () => void (on = false);
  }, [from?.query, from?.field, tick]);
  return name;
}
