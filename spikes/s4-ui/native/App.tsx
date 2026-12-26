// Expo entry. The screen-document server is the compiler's output (out/public) served over HTTP; on a
// device point S4_DOCS_URL at it. Tenant and roles are chosen at runtime (here from the URL on web, or the
// defaults below on a device), never baked into the build.
import { useEffect, useMemo, useState } from 'react';
import { Platform, Text } from 'react-native';
import type { ClientManifest } from '@s4/schema';
import { hashLocation, memoryLocation, readSelection, signOut, takeToken } from '@s4/runtime/host';
import { NativeApp } from './src/NativeApp';

const BASE = Platform.OS === 'web' ? '' : (process.env.EXPO_PUBLIC_S4_DOCS_URL ?? 'http://localhost:47302');
const CLIENT = Platform.OS === 'web' ? undefined : 'native-1.4';

export default function App() {
  const sel = useMemo(() => {
    const s = readSelection(Platform.OS === 'web' ? globalThis.location.search : '');
    // in a browser, the tab's sign-in as the Expo web export keeps it (session.web.ts): never a link's (GA22)
    const token = Platform.OS === 'web' ? takeToken(globalThis as any, { links: false }) : undefined;
    const t = token ? { ...s, token } : s;
    return CLIENT && t.client === 'web-1' ? { ...t, client: CLIENT } : t;
  }, []);
  // f-app-language: only a language the address names is asked for (readSelection fills in "en" otherwise)
  const asked = useMemo(() => (Platform.OS === 'web' ? (new URLSearchParams(globalThis.location.search).get('locale') ?? undefined) : undefined), []);
  const loc = useMemo(() => (Platform.OS === 'web' ? hashLocation('page.home') : memoryLocation('page.home')), []);
  const [manifest, setManifest] = useState<ClientManifest | null>(null);
  useEffect(() => {
    fetch(`${BASE}/clients.json`)
      .then((r) => r.json())
      .then((all: ClientManifest[]) => setManifest(all.find((c) => c.id === sel.client) ?? all.find((c) => c.id === 'native-1.4')!));
  }, [sel.client]);
  if (!manifest) return <Text>…</Text>;
  // G105: in a browser, sign out of the tab; a device has no sign-in yet, so no Sign out there
  const onSignOut = Platform.OS === 'web' ? (end?: string) => signOut(globalThis as any, end) : undefined;
  return <NativeApp base={BASE} sel={sel} asked={asked} manifest={manifest} location={loc} onSignOut={onSignOut} />;
}
