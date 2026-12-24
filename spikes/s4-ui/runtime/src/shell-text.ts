// G-UX-1, G37: the shell's own words before any document has arrived (it carries the screen strings, so none are
// there yet): the loading and error states and the retry button, per locale; G-PCC-SIGNOUT: the signed-out page (its
// line, the sign-in button, the line of an address that names no app, the line to use a sign-in link again). They are
// the core strings `state.loading`, `state.error`, `state.retry`, `state.signed_out`, `state.sign_in_again`,
// `state.no_app` and `state.sign_in_by_link` (fixtures/core/i18n.<locale>.yaml); a unit test keeps them equal.
export type ShellText = { loading: string; error: string; retry: string; signedOut: string; signInAgain: string; noApp: string; byLink: string };
export const SHELL_TEXT: Record<string, ShellText> = {
  en: { loading: 'Loading', error: 'This cannot be shown right now.', retry: 'Retry', signedOut: 'You are signed out.', signInAgain: 'Sign in again', noApp: 'This address does not open an app. Use the link you were given to sign in.', byLink: 'Use the link you were given to sign in again.' },
  fr: { loading: 'Chargement', error: 'Impossible d’afficher ceci pour le moment.', retry: 'Réessayer', signedOut: 'Vous êtes déconnecté.', signInAgain: 'Se reconnecter', noApp: 'Cette adresse n’ouvre aucune application. Utilisez le lien reçu pour vous connecter.', byLink: 'Utilisez le lien reçu pour vous reconnecter.' },
};

/** The shell's words for `locale` (its language part), English when the locale has none. */
export function shellText(locale: string | null | undefined): ShellText {
  return SHELL_TEXT[String(locale ?? '').split('-')[0]] ?? SHELL_TEXT.en;
}
