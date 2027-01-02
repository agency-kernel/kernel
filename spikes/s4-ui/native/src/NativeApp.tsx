// Expo app shell: same host and document as web, native components. Tenant and roles are runtime
// context (one binary for every agency), never build-time constants.
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { ActivityIndicator, Linking, Platform, Pressable, ScrollView, View, useWindowDimensions } from 'react-native';
import { familyFor, Text } from './text.tsx';
import { useBrandFonts } from './shell/brand-fonts';
import type { ClientManifest, DocNavItem } from '@s4/schema';
import { useLanguageChoice, useShownLanguage } from './shell/use-language.ts';
import { languageName, LAYOUT, openingHeader, shellText, type DeployState } from '@s4/runtime';
import { Icon } from './theme/Icon.tsx';
import { toHash, useDeploy, useMore, useReports, useScreenHost, type Loc, type Selection } from '@s4/runtime/host';
import { catchCrashes } from './shell/crashes';
import { PageScrollView } from './scroll/PageScroll.tsx';
import { buttonShape, sheetShape } from './button-shape.ts';
import { controlsShape, groupLook, navItemShape, sidebarShadow, tabMark } from './nav-shape.ts';
import { headingType } from './heading-type.ts';
import { nativeRegistry, ThemeCtx, webLink } from './registry.tsx';
import { groupOpen, onPage, toggleGroup, type GroupChoices } from '../../web/src/shell/groups.ts';
import { NativePopups } from '../../web/src/blocks/popup/native.tsx';
import { NativeOffline } from './shell/offline.tsx';
import { NativeModeSwitch } from '../../web/src/blocks/mode-switch/native.tsx';
import { badgeAtEnd, badgeName, useNavBadge, type BadgeApi } from '../../web/src/shell/nav-badge.ts';

const NO_API: BadgeApi = { query: () => Promise.resolve({ error: 'none' }) };

type LocationAdapter = { get(): Loc; set(l: Loc): void; subscribe(fn: () => void): () => void };
type Host = ReturnType<typeof useScreenHost>;

/** A navigation item's link: its route (or external href), whether it is the page on screen, its style and content.
 *  The hash app renders a hash anchor; the router app (src/shell) its router's link. */
export type NavLinkProps = { it: DocNavItem; to: Loc | null; selected: boolean; style: object; children: ReactNode; name?: string };

function HashNavLink({ it, to, selected, style, children, nav, name }: NavLinkProps & { nav: (l: Loc) => void }) {
  return (
    <Text
      role="link"
      aria-label={name}
      {...webLink(it.href ?? toHash(to!.page, to!.args), !!it.href)}
      aria-current={selected ? 'page' : undefined}
      onPress={() => {
        if (Platform.OS === 'web') return;
        if (it.href) Linking.openURL(it.href);
        else nav(to!);
      }}
      style={style}
    >
      {children}
    </Text>
  );
}

function NavLink({ it, current, pattern, theme, Link, iconOnly = false, api, strings, tick }: { it: DocNavItem; current: string; pattern: string; theme: Record<string, string>; Link: (p: NavLinkProps) => ReactNode; iconOnly?: boolean; api?: BadgeApi; strings?: Record<string, string>; tick?: unknown }) {
  // G-PCL-2: the item's count on its icon, like the web's; icon-only tabs keep the label as the link's name
  const badge = useNavBadge(api ?? NO_API, it.badge, tick);
  const name = iconOnly || badge ? badgeName(it.label, badge, strings?.['shell.nav.badge']) : undefined;
  const args = Object.fromEntries(Object.entries(it.args ?? {}).map(([k, v]) => [k, v.replace(/^"|"$/g, '')]));
  const selected = !it.href && current === it.route;
  const vertical = pattern !== 'sidebar';
  const shape = navItemShape(theme, selected, vertical);
  // G-PCL-12: in a sidebar the count is a pill at the end of the row, on the icon elsewhere
  const atEnd = badgeAtEnd(pattern);
  const pill = (style: object) => (
    <Text testID={`nav-badge-${it.id}`} style={{ minWidth: 18, paddingHorizontal: 5, borderRadius: 9, overflow: 'hidden', backgroundColor: theme['color.status.danger'], color: theme['color.text.inverse'], fontSize: 11, fontWeight: '700', lineHeight: 18, textAlign: 'center', ...style }}>
      {badge}
    </Text>
  );
  return (
    <Link
      it={it}
      to={it.href ? null : { page: it.route!, args }}
      selected={selected}
      name={name}
      style={{
        minHeight: iconOnly ? 48 : 44,
        justifyContent: !vertical && theme['layout.controls'] === 'side' ? 'flex-start' : 'center',
        ...shape.box,
        textAlign: vertical ? 'center' : 'left',
        fontSize: vertical ? 12 : 16,
        fontFamily: familyFor(theme['font.family.body']),
        textDecorationLine: 'none',
        color: selected ? theme['nav.item.current.text'] : theme['color.text.default'],
        backgroundColor: !selected ? 'transparent' : theme[pattern === 'bottom-tabs' ? 'nav.item.current.tab' : 'nav.item.current.background'],
        display: 'flex',
        flexDirection: vertical ? 'column' : 'row',
        alignItems: 'center',
        gap: vertical ? 0 : 8,
      } as any}
    >
      {/* G-UX-6: the item's registry icon, in the link's text colour (unknown: nothing) */}
      <View aria-hidden testID={`nav-icon-${it.icon}`} style={selected && pattern === 'bottom-tabs' ? tabMark(theme) : undefined}>
        <Icon name={it.icon} size={20} color={theme[selected ? 'nav.item.current.icon' : 'color.text.default']} />
        {badge && !atEnd ? pill({ position: 'absolute', top: -6, left: 12 }) : null}
      </View>
      {iconOnly ? null : <Text numberOfLines={1} style={shape.label}>{it.label}</Text>}
      {badge && atEnd ? pill({ marginLeft: 'auto' }) : null}
    </Link>
  );
}

/** A menu group's disclosure button (G-PCL-8: its case, icon and expanded look from the nav.group tokens). */
function NativeGroupButton({ g, expanded, theme, onPress }: { g: { label: string; icon?: string }; expanded: boolean; theme: Record<string, string>; onPress: () => void }) {
  const look = groupLook(theme, expanded);
  return (
    <Pressable
      role="button"
      aria-expanded={expanded}
      onPress={onPress}
      style={{ minHeight: 44, marginTop: 16, marginBottom: 4, marginHorizontal: 10, paddingHorizontal: look.padX, flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', backgroundColor: look.background, borderColor: look.border, borderWidth: look.borderWidth, borderRadius: look.radius }}
    >
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
        {g.icon ? <Icon name={g.icon} size={18} color={look.text} /> : null}
        <Text style={{ fontSize: 14, color: look.text, textTransform: look.transform }}>{g.label}</Text>
      </View>
      <View
        aria-hidden
        style={{ width: 0, height: 0, borderLeftWidth: 4, borderRightWidth: 4, borderTopWidth: 5, borderLeftColor: 'transparent', borderRightColor: 'transparent', borderTopColor: look.text, transform: [{ rotate: expanded ? '0deg' : '-90deg' }] }}
      />
    </Pressable>
  );
}

/** `asked`: the language the address asked for, if any (f-app-language: a selection's `locale` is "en" when none was). */
export function NativeApp({ base, sel: start, asked, manifest, location, onSignOut }: { base: string; sel: Selection; asked?: string; manifest: ClientManifest; location: LocationAdapter; onSignOut?: (endSession?: string) => void }) {
  const { width } = useWindowDimensions();
  const registry = useMemo(() => nativeRegistry(manifest.blocks), [manifest]);
  // f-app-language: the address's language is asked for; the shown one is settled among the agency's
  const { sel, setLocale } = useShownLanguage(start);
  const st = useScreenHost({ base, sel, width, registry, home: 'page.home', location, openLink: (h) => Linking.openURL(h) });
  useBrandFonts(sel.tenant, st.status === 'ready' ? st.theme['mode.scheme'] : undefined, base);
  const Link = useMemo(() => (p: NavLinkProps) => <HashNavLink {...p} nav={(l) => location.set(l)} />, [location]);
  const languages = useLanguageChoice(st.status === 'ready' ? st.ctx.api : undefined, asked, start.locale, setLocale);
  // k-client-diagnostics: what breaks is reported to our own server, naming the page shown, never the person
  useEffect(catchCrashes, []);
  useReports(st.status === 'ready' ? (st.ctx.api as any) : undefined, { client: 'native', app_version: manifest.app_version, platform: Platform.OS }, st.status === 'ready' ? st.doc.page : undefined);
  // k-deploy-refresh: the platform's oldest version for this phone
  const deploy = useDeploy(st.status === 'ready' ? (st.ctx.api as any) : undefined, { app_version: manifest.app_version, platform: manifest.platform });
  return <NativeChrome st={st} Link={Link} locale={sel.locale} onSignOut={onSignOut} languages={languages} deploy={deploy} />;
}

/** The app's chrome around the document on screen: the navigation in the document's pattern (bottom tabs, rail or
 *  sidebar, groups, "more"), the header, quick actions and the toast. `children` replaces the document's body (the
 *  router app renders it from the route on screen); `Link` renders the navigation's links. */
/** `onSignOut` (G105): how this app signs out (its entry knows: a browser tab forgets its token and leaves; a device
 *  has no sign-in yet); absent, the document's Sign out is not drawn. */
export function NativeChrome({ st, Link, children, locale, onSignOut, languages, deploy }: { st: Host; deploy?: DeployState | null; Link: (p: NavLinkProps) => ReactNode; children?: ReactNode; locale?: string; languages?: { offered: string[]; choose: (l: string) => void }; onSignOut?: (endSession?: string) => void }) {
  const { height } = useWindowDimensions();
  const [moreOpen, setMoreOpen] = useMore(st.status === 'ready' && 'nav' in st.doc ? st.doc.page : '');
  const [groupChoices, setGroupChoices] = useState<GroupChoices>({});
  // a new page opens the group that holds it (the reader's earlier choice for that group is forgotten)
  const shown = st.status === 'ready' && 'nav' in st.doc ? st.doc : null;
  const page = shown ? (shown.route === 'page.home' ? shown.page : shown.route) : '';
  useEffect(() => {
    if (shown) setGroupChoices((c) => onPage(c, shown.nav.items, page));
  }, [page]); // eslint-disable-line react-hooks/exhaustive-deps
  // G-UX-1, G37: the shell's own states before a document is there (see the web shell)
  if (st.status === 'loading')
    return (
      <View aria-busy testID="state-loading" role="status" style={{ padding: 16, flexDirection: 'row', gap: 8, alignItems: 'center' }}>
        <ActivityIndicator />
        <Text>{shellText(locale).loading}</Text>
      </View>
    );
  if (st.status === 'error')
    return (
      <View role="alert" testID="state-error" style={{ padding: 16, gap: 8, alignItems: 'flex-start' }}>
        <Text>{shellText(locale).error}</Text>
        <Pressable role="button" testID="state-retry" onPress={st.retry}>
          <Text>{shellText(locale).retry}</Text>
        </Pressable>
      </View>
    );
  // p-access-closed-page: the server refused the person (their access is closed): one line and Sign out, nothing else
  if (st.status === 'access_closed')
    return (
      <View testID="state-access-closed" role="main" style={{ padding: 16, gap: 12, alignItems: 'flex-start' }}>
        <Text role="heading" aria-level={1}>
          {shellText(locale).accessClosed}
        </Text>
        {onSignOut ? (
          <Pressable role="button" testID="access-closed-sign-out" onPress={() => onSignOut(st.endSession)}>
            <Text>{shellText(locale).signOut}</Text>
          </Pressable>
        ) : null}
      </View>
    );
  if (st.status === 'update')
    return (
      <View testID="state-ready" style={{ padding: 16 }}>
        <View role="main">
          <Text role="alert">{st.doc.text}</Text>
        </View>
      </View>
    );
  // k-deploy-refresh: too old, and nothing in progress any more (the banner told them first); its store updates it
  if (deploy?.asking)
    return (
      <View testID="state-ready" style={{ padding: LAYOUT.pad }}>
        <View role="main" testID="deploy-update">
          <Text role="alert">{shellText(locale).updateNeeded}</Text>
        </View>
      </View>
    );
  const { doc, theme, ctx } = st;
  const pattern = doc.nav.pattern;
  // G-PCL-2: icon-only bottom tabs (sent for bottom tabs only) and the API and strings each item's badge reads
  const iconOnly = doc.nav.tab_labels === false;
  const badgeProps = { api: ctx.api as any, strings: doc.strings, tick: `${ctx.tick}:${doc.page}` };
  const current = doc.route === 'page.home' ? doc.page : doc.route;
  const side = pattern === 'rail' ? LAYOUT.nav.rail : pattern === 'sidebar' ? LAYOUT.nav.sidebar : 0;
  const footer = pattern === 'bottom-tabs' ? [] : doc.nav.items.filter((i) => i.place === 'footer');
  const ungrouped = doc.nav.items.filter((i) => i.place !== 'footer' && (!i.group || pattern === 'bottom-tabs'));
  // ds-nav: with the shell's controls in the side menu the title comes first on every page; a phone keeps its bar
  const atSide = theme['layout.controls'] === 'side' && pattern !== 'bottom-tabs';
  const qa = doc.nav.quick_actions;
  const quickActions = pattern !== 'bottom-tabs' && qa.length > 0 && (
    <View style={{ flexDirection: pattern === 'rail' ? 'column' : 'row', flexWrap: 'wrap', gap: 8 }}>
      {qa.map((a, i) => (
        <Pressable key={i} role="button" onPress={() => ctx.run(a)} style={{ minHeight: 44, justifyContent: 'center', ...buttonShape(theme, 'primary').box, backgroundColor: theme['button.primary.background'] }}>
          <Text style={{ color: theme['button.primary.text'], fontSize: 16, ...buttonShape(theme, 'primary').label }}>{a.kind === 'command' ? a.label : ''}</Text>
        </Pressable>
      ))}
    </View>
  );
  const controls = (
    <>
      {doc.nav.mode_switch && <NativeModeSwitch node={{ id: 'shell-mode-switch', props: doc.nav.mode_switch }} ctx={ctx} />}
      {/* f-app-language: two languages or more offered, each by its own name, the shown one checked */}
      {languages && languages.offered.length > 1 && (
        <View role="radiogroup" aria-label={doc.strings['shell.language'] ?? 'shell.language'} style={{ flexDirection: atSide && pattern === 'rail' ? 'column' : 'row', flexWrap: 'wrap', gap: 4 }}>
          {languages.offered.map((l) => (
            <Pressable key={l} role="radio" aria-checked={l === locale} onPress={() => languages.choose(l)} style={{ minHeight: 44, justifyContent: 'center', paddingHorizontal: 8 }}>
              <Text style={{ fontSize: 16, color: theme['color.text.default'], fontWeight: l === locale ? '700' : '400' }}>{languageName(l)}</Text>
            </Pressable>
          ))}
        </View>
      )}
      {doc.nav.sign_out && onSignOut && (
        <Pressable role="button" testID="sign-out" onPress={() => onSignOut(doc.nav.sign_out!.end_session)} style={{ minHeight: 44, justifyContent: 'center', paddingHorizontal: 12 }}>
          <Text style={{ fontSize: 16, color: theme['color.text.default'] }}>{doc.strings['shell.sign_out'] ?? 'shell.sign_out'}</Text>
        </Pressable>
      )}
    </>
  );
  const entries = (
    <>
      <View role="list" style={pattern === 'bottom-tabs' ? { flexDirection: 'row' } : undefined}>
        {ungrouped.map((it) => (
          <View role="listitem" key={it.id} style={pattern === 'bottom-tabs' ? { flex: 1, minWidth: 0 } : undefined}>
            <NavLink it={it} current={current} pattern={pattern} theme={theme} Link={Link} iconOnly={iconOnly} {...badgeProps} />
          </View>
        ))}
        {doc.nav.more.length > 0 && (
          <View role="listitem" style={{ flex: 1 }}>
            <Pressable role="button" aria-expanded={moreOpen} aria-label={iconOnly ? doc.strings['runtime.more'] : undefined} onPress={() => setMoreOpen(!moreOpen)} style={{ minHeight: 44, alignItems: 'center', justifyContent: 'center' }}>
              <View aria-hidden testID="nav-icon-more-horizontal">
                <Icon name="more-horizontal" size={20} color={theme['color.text.default']} />
              </View>
              {iconOnly ? null : <Text style={{ fontSize: 12, color: theme['color.text.default'] }}>{doc.strings['runtime.more']}</Text>}
            </Pressable>
          </View>
        )}
      </View>
      {pattern !== 'bottom-tabs' &&
        doc.nav.groups
          .filter((g) => doc.nav.items.some((i) => i.group === g.id && i.place !== 'footer'))
          .map((g) => (
            <View key={g.id} role="group" aria-label={g.label}>
              <NativeGroupButton g={g} expanded={groupOpen(g, doc.nav.items, current, groupChoices)} theme={theme} onPress={() => setGroupChoices((c) => toggleGroup(c, g, doc.nav.items, current))} />
              <View role="list" style={groupOpen(g, doc.nav.items, current, groupChoices) ? undefined : { display: 'none' }}>
                {doc.nav.items
                  .filter((i) => i.group === g.id && i.place !== 'footer')
                  .map((it) => (
                    <View role="listitem" key={it.id}>
                      <NavLink it={it} current={current} pattern={pattern} theme={theme} Link={Link} {...badgeProps} />
                    </View>
                  ))}
              </View>
            </View>
          ))}
      {footer.length > 0 && (
        <View role="list" style={{ marginTop: 'auto', paddingTop: 16, borderTopWidth: 1, borderColor: theme['color.surface.border'] }}>
          {footer.map((it) => (
            <View role="listitem" key={it.id}>
              <NavLink it={it} current={current} pattern={pattern} theme={theme} Link={Link} {...badgeProps} />
            </View>
          ))}
        </View>
      )}
      {moreOpen && (
        // never taller than the window: what does not fit is scrolled to
        <ScrollView role="list" style={{ maxHeight: height - 80 }}>
          {doc.nav.more.map((it) => (
            <View role="listitem" key={it.id}>
              <NavLink it={it} current={current} pattern={pattern} theme={theme} Link={Link} {...badgeProps} />
            </View>
          ))}
        </ScrollView>
      )}
    </>
  );
  // on a phone whose look puts the title under the bar it is drawn after the controls: React Native has no `order`
  const titleLast = theme['layout.controls'] === 'side' && !atSide && !openingHeader(doc.root);
  const title = (
    <Text role="heading" aria-level={1} style={{ ...(titleLast ? { width: '100%' as const } : {}), fontSize: parseFloat(theme['font.size.title']), ...headingType(theme, 'title', parseFloat(theme['font.size.title'])), color: theme['color.text.default'], fontFamily: familyFor(theme['font.family.body']) }}>
      {doc.title}
    </Text>
  );
  // a rail in a low window has no room for both: its controls scroll with its entries, as on the web
  const low = pattern === 'rail' && height <= 640;
  const foot = atSide ? <View style={controlsShape(theme, pattern === 'rail')}>{controls}</View> : null;
  const navView = (
    <View
      role="navigation"
      aria-label={doc.strings['runtime.main_nav'] ?? 'Main'}
      style={
        pattern === 'bottom-tabs'
          ? ({ position: Platform.OS === 'web' ? 'fixed' : 'absolute', left: 0, right: 0, bottom: 0, backgroundColor: theme['nav.tab.background'], borderTopWidth: 1, borderColor: theme['color.surface.border'] } as any)
          : { width: side, paddingVertical: 16, paddingHorizontal: pattern === 'rail' ? 4 : 8, backgroundColor: theme['sidebar.background.start'] ?? theme['color.surface.raised'], borderRightWidth: 1, borderColor: theme['color.surface.border'], ...(atSide && Platform.OS === 'web' ? { position: 'sticky', top: 0, height } as object : {}), ...sidebarShadow(theme) }
      }
    >
      {atSide && quickActions ? <View style={{ marginBottom: parseFloat(theme['space.3']) }}>{quickActions}</View> : null}
      {atSide ? <ScrollView style={{ flex: 1 }} contentContainerStyle={{ flexGrow: 1 }}>{entries}{low && foot}</ScrollView> : entries}
      {!low && foot}
    </View>
  );
  return (
    <ThemeCtx.Provider value={theme}>
      <View testID="state-ready" style={{ flex: 1, width: '100%', flexDirection: pattern === 'bottom-tabs' ? 'column' : 'row', minHeight: height, backgroundColor: theme['sheet.frame'] }}>
        {pattern !== 'bottom-tabs' && navView}
        <PageScrollView style={{ flex: 1, ...sheetShape(theme) }} contentContainerStyle={{ padding: LAYOUT.pad, paddingBottom: pattern === 'bottom-tabs' ? 88 : LAYOUT.pad }} page={doc.page} refresh={ctx.refresh} label={doc.strings['state.loading'] ?? 'state.loading'} tint={theme['color.brand.primary']}>
          {deploy?.tooOld && !deploy.asking ? (
            <Text role="status" testID="deploy-too-old" style={{ marginBottom: LAYOUT.gap, color: theme['color.text.default'] }}>
              {shellText(locale).updateSoon}
            </Text>
          ) : null}
          <View role="banner" style={atSide && openingHeader(doc.root) ? { display: 'none' } : { flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'space-between', alignItems: 'center', gap: 12, marginBottom: 12 }}>
            {/* G-PCC-PW9: a page that opens with its own page-header@1 shows the title there, once */}
            {openingHeader(doc.root) ? <View style={{ flex: 1 }} /> : titleLast ? null : title}
            {atSide ? null : controls}
            {atSide ? null : quickActions}
            {titleLast ? title : null}
          </View>
          <NativePopups ctx={ctx} signOut={doc.nav.sign_out && onSignOut ? () => onSignOut(doc.nav.sign_out!.end_session) : undefined} />
          <NativeOffline ctx={ctx} text={doc.strings['runtime.offline'] ?? 'runtime.offline'} />
          {children ?? <View role="main">{ctx.render(doc.root)}</View>}
          {st.toast && <Text role="status">{st.toast}</Text>}
        </PageScrollView>
        {pattern === 'bottom-tabs' && qa.length > 0 && (
          <Pressable
            role="button"
            aria-label={qa[0].kind === 'command' ? qa[0].label : ''}
            onPress={() => ctx.run(qa[0])}
            style={{ position: Platform.OS === 'web' ? 'fixed' : 'absolute', right: 16, bottom: 80, width: 56, height: 56, borderRadius: 28, alignItems: 'center', justifyContent: 'center', backgroundColor: theme['color.brand.primary'] } as any}
          >
            <Text aria-hidden style={{ color: theme['color.brand.onPrimary'], fontSize: 24 }}>
              ＋
            </Text>
          </Pressable>
        )}
        {pattern === 'bottom-tabs' && navView}
      </View>
    </ThemeCtx.Provider>
  );
}
