import en from './i18n/en.json';
import fr from './i18n/fr.json';

export type Key = keyof typeof en;
const BUNDLES: Record<string, Record<Key, string>> = { en, fr };

/** The console's strings in the chosen locale (English for an unknown one), `{name}` holes filled from `vars`. */
export function strings(locale: string) {
  const b = BUNDLES[locale] ?? en;
  return (key: Key, vars: Record<string, string | number> = {}) =>
    b[key].replace(/\{(\w+)\}/g, (_, n: string) => (n in vars ? String(vars[n]) : `{${n}}`));
}
export type T = ReturnType<typeof strings>;
