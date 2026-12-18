// G-UX-1, G37: the shell's own words before any document has arrived (it carries the screen strings, so none are
// there yet): the loading and error states and the retry button, per locale. They are the core strings
// `state.loading`, `state.error` and `state.retry` (fixtures/core/i18n.<locale>.yaml); a unit test keeps them equal.
export const SHELL_TEXT: Record<string, { loading: string; error: string; retry: string }> = {
  en: { loading: 'Loading', error: 'This cannot be shown right now.', retry: 'Retry' },
  fr: { loading: 'Chargement', error: 'Impossible d’afficher ceci pour le moment.', retry: 'Réessayer' },
};

/** The shell's words for `locale` (its language part), English when the locale has none. */
export function shellText(locale: string | null | undefined): { loading: string; error: string; retry: string } {
  return SHELL_TEXT[String(locale ?? '').split('-')[0]] ?? SHELL_TEXT.en;
}
