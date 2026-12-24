// f-app-language on a device: the phone's language, and the person's choice for the app's life. The app has no
// storage package yet, so a choice is not kept across launches; the web export keeps it (language.web.ts).
let kept: string | undefined;

/** The phone's languages, most preferred first (from the platform's `Intl`). */
export function deviceLanguages(): string[] {
  try {
    return [Intl.DateTimeFormat().resolvedOptions().locale];
  } catch {
    return [];
  }
}

export function keptLanguage(): string | undefined {
  return kept;
}

export function keepLanguage(lang: string): void {
  kept = lang;
}
