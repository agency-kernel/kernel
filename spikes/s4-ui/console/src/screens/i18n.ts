import en from './en.json';
import fr from './fr.json';

export type SKey = keyof typeof en;
const BUNDLES: Record<string, Record<SKey, string>> = { en, fr };

/** The Screens page's strings (its own files, same keys, sorted), `{name}` holes filled from `vars`. */
export function screenStrings(locale: string) {
  const b = BUNDLES[locale] ?? en;
  return (key: SKey, vars: Record<string, string | number> = {}) =>
    b[key].replace(/\{(\w+)\}/g, (_, n: string) => (n in vars ? String(vars[n]) : `{${n}}`));
}
export type ST = ReturnType<typeof screenStrings>;
