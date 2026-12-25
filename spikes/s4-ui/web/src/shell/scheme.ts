// The shell's light/dark switch, platform-neutral: the scheme the reader chose, kept on the device and, where a server
// keeps the person's preferences (k-user-prefs, `prefs.scheme`), with the person on every device; and what the switch
// shows and sets. The address's `scheme` wins over the choice; without either the theme's own scheme applies.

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

/** The person's kept scheme (`scheme` of their preferences), light or dark only; else none (the device's stays). */
export function keptScheme(prefs: Record<string, string> | null | undefined): 'light' | 'dark' | undefined {
  const s = prefs?.scheme;
  return s === 'light' || s === 'dark' ? s : undefined;
}

/**
 * Where the web shell keeps a person's choice that the server has not kept yet: one key per tenant and person
 * (`principalOf`), holding the scheme itself, so a shared device never sends one person's choice as another's. It is
 * set before the write and cleared once a write of that same scheme is kept.
 */
export function unsentKey(tenant: string, principal: string): string {
  return `s4.scheme.unsent:${tenant}/${principal}`;
}

/**
 * At an opening, with the person's preferences read: their own choice not kept yet (their mark) wins, is shown and
 * sent again; else their kept scheme is shown; else nothing changes (the device's stays).
 */
export function schemeAtOpening(
  unsent: string | null,
  kept: 'light' | 'dark' | undefined,
): { show?: 'light' | 'dark'; send?: 'light' | 'dark' } {
  if (unsent === 'light' || unsent === 'dark') return { show: unsent, send: unsent };
  return kept ? { show: kept } : {};
}
