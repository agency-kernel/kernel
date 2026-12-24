// f-app-language in the web export: the browser's languages, and the person's choice kept on the device under the
// same key as the web app's (one choice for both apps of an agency in one browser).
import { LANGUAGE_KEY } from '@s4/runtime';

export function deviceLanguages(): string[] {
  return [...(window.navigator.languages ?? [])];
}

export function keptLanguage(): string | undefined {
  try {
    return window.localStorage.getItem(LANGUAGE_KEY) ?? undefined;
  } catch {
    return undefined;
  }
}

export function keepLanguage(lang: string): void {
  try {
    window.localStorage.setItem(LANGUAGE_KEY, lang);
  } catch {
    // storage refused (a private window): the choice holds for this page
  }
}
