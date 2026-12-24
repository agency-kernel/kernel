// f-app-language: the agency's languages (`GET /v1/languages`), read once per API, for the web app and the phone app.
import { useEffect, useState } from 'react';
import type { AppLanguages } from './languages.ts';

type LanguagesApi = { languages?: () => Promise<AppLanguages | { error: unknown }> };

/** The agency's languages; none until read, and none on a refused read (no choice). */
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
