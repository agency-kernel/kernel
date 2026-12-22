import { createContext, useContext } from 'react';
import en from './i18n/en.json';
import fr from './i18n/fr.json';

export type Key = keyof typeof en;
const BUNDLES: Record<string, Record<Key, string>> = { en, fr };

/** The languages the console has text for, each named in itself. Both always: no setting removes one. */
export const LANGUAGES: readonly { code: string; name: string }[] = Object.entries(BUNDLES).map(([code, b]) => ({ code, name: b['lang.self'] }));

/** Where the choice is kept in this browser (not the session's: it outlives sign-out). */
export const SAVED_LANGUAGE = 'console.locale';

/** A language the console has, for a tag such as `fr-CA` (`fr`), else none. */
export function supported(tag: string | null | undefined): string | undefined {
  if (!tag) return undefined;
  const t = tag.toLowerCase();
  return BUNDLES[t] ? t : BUNDLES[t.split('-')[0]] ? t.split('-')[0] : undefined;
}

/**
 * The console's language: `?locale=` in the address, then the choice saved in this browser, then the browser's own
 * languages in order, then English. A language the console has no text for is passed over.
 */
export function pickLanguage(search: string, saved: string | null, browser: readonly string[]): string {
  return supported(new URLSearchParams(search).get('locale')) ?? supported(saved) ?? browser.map(supported).find(Boolean) ?? 'en';
}

/** The console's strings in the chosen locale (English for an unknown one), `{name}` holes filled from `vars`. */
export function strings(locale: string) {
  const b = BUNDLES[locale] ?? en;
  return (key: Key, vars: Record<string, string | number> = {}) =>
    b[key].replace(/\{(\w+)\}/g, (_, n: string) => (n in vars ? String(vars[n]) : `{${n}}`));
}
export type T = ReturnType<typeof strings>;

/** The console's language now, its strings, and the way to change it (no reload: the page and its changes stay). */
export type Lang = { t: T; locale: string; setLocale: (code: string) => void };
export const LangContext = createContext<Lang>({ t: strings('en'), locale: 'en', setLocale: () => {} });
export const useLang = () => useContext(LangContext);
