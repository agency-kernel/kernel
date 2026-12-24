// f-app-language in the phone app (the router shell and the spike's entry): the language shown, settled among the
// agency's languages once the host has read them (`GET /v1/languages`), then the person's choice from the header.
import { useEffect, useMemo, useRef, useState } from 'react';
import { chooseLanguage } from '@s4/runtime';
import { useAppLanguages, type Selection } from '@s4/runtime/host';
import { deviceLanguages, keepLanguage, keptLanguage } from './language';

/** The selection in the language shown, and its setter (for `useLanguageChoice`). */
export function useShownLanguage(sel: Selection) {
  const [locale, setLocale] = useState(sel.locale);
  return { sel: useMemo(() => ({ ...sel, locale }), [sel, locale]), setLocale };
}

/** Settles the language once, when the agency's are first read (the address's, the kept choice, the device's, the
 *  default); gives the header's choice. None while unread or refused. Once only: a new language rebuilds the API,
 *  which reads the languages again, and settling again would put the address's language back over the choice. */
export function useLanguageChoice(api: unknown, asked: string | undefined, fallback: string, setLocale: (l: string) => void) {
  const langs = useAppLanguages(api as any);
  const settled = useRef(false);
  useEffect(() => {
    if (!langs || settled.current) return;
    settled.current = true;
    setLocale(chooseLanguage({ asked, kept: keptLanguage(), device: deviceLanguages(), langs, fallback }));
  }, [langs]);
  return langs && { offered: langs.offered, choose: (l: string) => (keepLanguage(l), setLocale(l)) };
}
