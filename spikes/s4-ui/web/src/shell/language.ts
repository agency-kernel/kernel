// f-app-language part 3, web: the agency's languages (`GET /v1/languages`) read once, the language settled among
// them on load, and the person's choice from the user menu. The app's language is the address's `locale`
// (readSelection), so settling or choosing one writes it there and loads the page again.
import { useEffect, useState } from 'react';
import { chooseLanguage, LANGUAGE_KEY, type AppLanguages } from '@s4/runtime';
import { deviceStore } from '../install.ts';

type LanguagesApi = { languages?: () => Promise<AppLanguages | { error: unknown }> };

/** The agency's languages, read once per API; none until read, and none on a refused read (no choice). */
export function useAppLanguages(api: LanguagesApi | undefined): AppLanguages | undefined {
  const [langs, setLangs] = useState<AppLanguages | undefined>(undefined);
  useEffect(() => {
    let on = true;
    if (!api?.languages) return setLangs(undefined);
    api
      .languages()
      .then((r) => on && setLangs('offered' in r ? r : undefined))
      .catch(() => on && setLangs(undefined));
    return () => void (on = false);
  }, [api]);
  return langs;
}

/** Whether the page may load again in another language: where the browser refuses the tab's storage the sign-in
 *  lives in this page only, and a reload would sign the person out. Then the address's language stands, no choice. */
export function canReload(w: Window): boolean {
  try {
    w.sessionStorage.getItem(LANGUAGE_KEY);
    return true;
  } catch {
    return false;
  }
}

/** Opens the page again in `lang` (the address's `locale`), unless it is already shown. */
function show(w: Window, lang: string, current: string): void {
  if (lang === current) return;
  const u = new URL(w.location.href);
  u.searchParams.set('locale', lang);
  w.location.replace(u.toString());
}

/** On load: the language the agency offers that the address, the device's kept choice, the browser and the
 *  agency's default give, in that order (`chooseLanguage`). */
export function settleLanguage(w: Window, langs: AppLanguages, asked: string | undefined, current: string): void {
  if (!canReload(w)) return;
  const kept = deviceStore.get(LANGUAGE_KEY) ?? undefined;
  show(w, chooseLanguage({ asked, kept, device: w.navigator.languages ?? [], langs, fallback: current }), current);
}

/** The person's choice: kept on the device, and the page shown in it. */
export function chooseIn(w: Window, lang: string, current: string): void {
  deviceStore.set(LANGUAGE_KEY, lang);
  show(w, lang, current);
}
