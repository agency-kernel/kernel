// The shell's light/dark switch, platform-neutral: the scheme the reader chose, kept on the device, and what the
// switch shows and sets. The address's `scheme` wins over the choice; without either the theme's own scheme applies.

/** Where the web shell keeps the reader's choice (one per device, every tenant). */
export const SCHEME_KEY = 's4.scheme';

/** The scheme to ask the host for: the address's, else the reader's stored choice (light or dark only), else none. */
export function chosenScheme(fromAddress: string | undefined, stored: string | null): string | undefined {
  if (fromAddress) return fromAddress;
  return stored === 'light' || stored === 'dark' ? stored : undefined;
}

/** The switch is on when the scheme on screen is dark; any other scheme (light, high contrast) reads as off. */
export function isDark(scheme: string | undefined): boolean {
  return scheme === 'dark';
}

/** The scheme a press of the switch sets: dark when it was off, light when it was on. */
export function flipScheme(scheme: string | undefined): 'light' | 'dark' {
  return isDark(scheme) ? 'light' : 'dark';
}
