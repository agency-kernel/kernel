// f-app-language part 3: which language the apps open in, among those the agency offers (`GET /v1/languages`,
// kernel `languages`). The order: a language asked for (the address's `locale`), then the person's own choice kept on
// the device, then the browser's or phone's languages, then the agency's default. Only an offered language is
// taken; with none offered (no choice) the asked one stands, as before.

/** As `GET /v1/languages` serves it: the agency's languages in its order (empty: no choice) and its default. */
export type AppLanguages = { offered: string[]; default: string };

/** Where the person's own choice is kept on the device. */
export const LANGUAGE_KEY = 's4.language';

/** A language tag's primary part, lower case ("fr-CA" gives "fr"). */
export function primary(tag: string): string {
  return tag.split(/[-_]/)[0].toLowerCase();
}

export function chooseLanguage(o: { asked?: string; kept?: string; device: readonly string[]; langs: AppLanguages; fallback: string }): string {
  const { offered } = o.langs;
  if (offered.length === 0) return o.asked ?? o.fallback;
  const pick = (t: string | undefined) => (t ? offered.find((l) => l === primary(t)) : undefined);
  return pick(o.asked) ?? pick(o.kept) ?? o.device.map(pick).find(Boolean) ?? (offered.includes(o.langs.default) ? o.langs.default : offered[0]);
}

/** A language's name in that language, capitalised ("fr" gives "Français"); the tag itself where none is known. */
export function languageName(tag: string): string {
  let n: string | undefined;
  try {
    n = new Intl.DisplayNames([tag], { type: 'language' }).of(tag);
  } catch {
    n = undefined;
  }
  const name = n && n !== tag ? n : tag;
  return name.charAt(0).toLocaleUpperCase(tag) + name.slice(1);
}
