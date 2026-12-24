// The session of the usager app on a device: where the screen documents are served from and which tenant, roles,
// client and locale they are compiled for. Tenant and roles are runtime context (one binary for every agency), never
// build-time constants; until a device sign-in exists they come from the defaults below (the same as the spike's
// native entry). The web export's session is session.web.ts (the address bar and the tab's storage).
import { readSelection, type Loc, type Selection } from '@s4/runtime/host';

/** `signOut` (G105): how this session ends; absent where there is no sign-in to end (a device, until it has one). */
/** `asked`: the language the address asked for (f-app-language), if any; a device has no address. */
export type Session = { base: string; sel: Selection; asked?: string; signOut?: (endSession?: string) => void };

/** The client manifest a native build declares when the address names none. */
export const NATIVE_CLIENT = 'native-1.4';

/** The session: on a device, at once (no address bar, no browser sign-in; session.web.ts has both). */
export function sessionReady(): Promise<Session> {
  return Promise.resolve(startSession());
}

function startSession(): Session {
  return {
    base: process.env.EXPO_PUBLIC_S4_DOCS_URL ?? 'http://localhost:47302',
    sel: { ...readSelection(''), client: NATIVE_CLIENT },
  };
}

/** Hash routes are a web address thing: nothing to bridge on a device. */
export function onHashRoute(_fn: (l: Loc, replace: boolean) => void): () => void {
  return () => {};
}
