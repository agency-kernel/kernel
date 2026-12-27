// Row k-call-guests part 4: the guest's join page draws no screen document (it is outside the signed-in app), so the
// build writes what it needs beside the agency's look: `theme/<name>/guest.json`, the agency's languages and, per
// language, the call's words (`video.*`, the agency's own wording over the core's). Nothing else: no route, no role,
// no row.
import type { Bundle } from './compile.ts';

export function guestStrings(bundle: Pick<Bundle, 'files' | 'strings'>): { locales: string[]; strings: Record<string, Record<string, string>> } {
  const locales = [...bundle.files.tenant.locales];
  const strings: Record<string, Record<string, string>> = {};
  for (const l of locales) strings[l] = Object.fromEntries(Object.entries(bundle.strings[l] ?? {}).filter(([k]) => k.startsWith('video.')));
  return { locales, strings };
}
