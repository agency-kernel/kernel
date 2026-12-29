// Expo entry. The screen-document server is the compiler's output (out/public) served over HTTP; on a
// device point S4_DOCS_URL at it. Tenant and roles are chosen at runtime (here from the URL on web, or the
// defaults below on a device), never baked into the build.
import { useEffect, useMemo, useState } from 'react';
import { Platform, Text } from 'react-native';
import type { ClientManifest } from '@s4/schema';
import { hashLocation, memoryLocation, readSelection, signOut } from '@s4/runtime/host';
import { NativeApp } from './src/NativeApp';
import { catchCrashes } from './src/shell/crashes';

const BASE = Platform.OS === 'web' ? '' : (process.env.EXPO_PUBLIC_S4_DOCS_URL ?? 'http://localhost:47302');
const CLIENT = Platform.OS === 'web' ? undefined : 'native-1.4';
// k-client-diagnostics: from the start, so a crash while the app reads its clients file is kept and sent once the app
// has its API (runtime `diagnostics`); NativeApp's own effect shares it
catchCrashes();

export default function App() {
  const sel = useMemo(() => {
    const s = readSelection(Platform.OS === 'web' ? globalThis.location.search : '');
    return CLIENT && s.client === 'web-1' ? { ...s, client: CLIENT } : s;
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
