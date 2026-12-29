// The usager app's shell under Expo Router (native/app/_layout.tsx): one screen host for the whole app (the tenant's
// data and theme are loaded once), its location backed by the router, and the chrome around the route's screen (the
// spike's native chrome, NativeChrome: the document's navigation in its pattern, bottom tabs on a phone, the header,
// quick actions, the toast) with router links. The route files (native/app/**) render the
// document body through <PageBody/>. Nothing here knows a tenant, a role or a page: the documents say which pages a
// reader has, which one is their home and how they are reached (rule H1).
import { createContext, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { Linking, Platform, View, useWindowDimensions } from 'react-native';
import { Text } from '../text.tsx';
import { Link, Slot, useGlobalSearchParams, usePathname, useRouter } from 'expo-router';
import type { ClientManifest } from '@s4/schema';
import { useDeploy, useReports, useScreenHost, type Loc } from '@s4/runtime/host';
import { useBrandFonts } from './brand-fonts';
import { catchCrashes } from './crashes';
import { fetchRetrying } from '@s4/runtime';
import { NativeChrome, type NavLinkProps } from '../NativeApp.tsx';
import { nativeRegistry, webLink } from '../registry.tsx';
import { HOME, locFor, pathFor } from './routes.ts';
import { onHashRoute, sessionReady, type Session } from './session';
import { useLanguageChoice, useShownLanguage } from './use-language.ts';

type Host = ReturnType<typeof useScreenHost>;
const HostCtx = createContext<Host | null>(null);

/** The router as the screen host's location: the current route comes from the router's path, a move is a push. */
function useRouterLocation() {
  const router = useRouter();
  const pathname = usePathname();
  const params = useGlobalSearchParams();
  const loc = useMemo(() => locFor(pathname, params) ?? { page: HOME, args: {} }, [pathname, JSON.stringify(params)]);
  const cur = useRef(loc);
  const subs = useRef(new Set<() => void>());
  const adapter = useMemo(
    () => ({
      get: () => cur.current,
      set: (l: Loc) => router.push(pathFor(l) as any),
      subscribe: (fn: () => void) => {
        subs.current.add(fn);
        return () => void subs.current.delete(fn);
      },
    }),
    [router],
  );
  useEffect(() => {
    if (pathFor(cur.current) === pathFor(loc)) return;
    cur.current = loc;
    subs.current.forEach((f) => f());
  }, [loc]);
  // a block's hash link (web) opens the route's path
  useEffect(() => onHashRoute((l, replace) => (replace ? router.replace(pathFor(l) as any) : router.push(pathFor(l) as any))), [router]);
  return adapter;
}

export function Shell() {
  // the session once the browser sign-in has run (a tab on its way to the provider never gets one)
  const [session, setSession] = useState<Session | null>(null);
  const [manifest, setManifest] = useState<ClientManifest | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => void sessionReady().then(setSession), []);
  useEffect(() => {
    if (!session) return;
    fetchRetrying(`${session.base}/clients.json`)
      .then((r) => r.json())
      .then((all: ClientManifest[]) => {
        const m = all.find((c) => c.id === session.sel.client);
        if (m) setManifest(m);
        else setFailed(`unknown client ${session.sel.client}`);
      }, (e) => setFailed(String(e)));
  }, [session]);
  if (failed) return <Text role="alert">{failed}</Text>;
  if (!session || !manifest) return <View aria-busy testID="state-loading" />;
  return <Hosted session={session} manifest={manifest} />;
}

function Hosted({ session, manifest }: { session: Session; manifest: ClientManifest }) {
  const { width } = useWindowDimensions();
  const location = useRouterLocation();
  const registry = useMemo(() => nativeRegistry(manifest.blocks), [manifest]);
  // f-app-language: the language shown, settled among the agency's once they are read, then the person's choice
  const { sel, setLocale } = useShownLanguage(session.sel);
  const st = useScreenHost({ base: session.base, sel, width, registry, home: HOME, location, openLink: (h) => Linking.openURL(h) });
  useBrandFonts(sel.tenant, st.status === 'ready' ? st.theme['mode.scheme'] : undefined, session.base);
  // test hook, beside the host's own (__s4): the route the host opened, with its args (native/test/**)
  (globalThis as any).__s4route = st.loc;
  const languages = useLanguageChoice(st.status === 'ready' ? st.ctx.api : undefined, session.asked, session.sel.locale, setLocale);
  // k-client-diagnostics, as in NativeApp: what breaks is reported, naming the page shown, never the person
  useEffect(catchCrashes, []);
  useReports(st.status === 'ready' ? (st.ctx.api as any) : undefined, { client: 'native', app_version: manifest.app_version, platform: Platform.OS }, st.status === 'ready' ? st.doc.page : undefined);
  // k-deploy-refresh, as in NativeApp: the platform's oldest version for this phone
  const deploy = useDeploy(st.status === 'ready' ? (st.ctx.api as any) : undefined, { app_version: manifest.app_version, platform: manifest.platform });
  return (
    <HostCtx.Provider value={st}>
      <NativeChrome st={st} Link={RouterNavLink} locale={sel.locale} onSignOut={session.signOut} languages={languages} deploy={deploy}>
        <Slot />
      </NativeChrome>
    </HostCtx.Provider>
  );
}

/** The screen document's body, for the route on screen (rendered by every route file). */
export function PageBody() {
  const st = useContext(HostCtx);
  if (!st || st.status !== 'ready') return null;
  return <View role="main">{st.ctx.render(st.doc.root)}</View>;
}

/** A navigation item as a router link: a real path (`href` on the web), pushed on press. */
function RouterNavLink({ it, to, selected, style, children, name }: NavLinkProps) {
  if (!to)
    return (
      <Text role="link" aria-label={name} style={style} onPress={() => Linking.openURL(it.href!)} {...webLink(it.href!, true)}>
        {children}
      </Text>
    );
  return (
    <Link href={pathFor(to) as any} role="link" aria-label={name} aria-current={selected ? 'page' : undefined} style={style}>
      {children}
    </Link>
  );
}
