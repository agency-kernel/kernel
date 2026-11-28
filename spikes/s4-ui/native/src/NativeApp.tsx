// Expo app shell: same host and document as web, native components. Tenant and roles are runtime
// context (one binary for every agency), never build-time constants.
import { useMemo, useState } from 'react';
import { Linking, Platform, Pressable, ScrollView, Text, View, useWindowDimensions } from 'react-native';
import type { ClientManifest, DocNavItem } from '@s4/schema';
import { ICONS, LAYOUT } from '@s4/runtime';
import { toHash, useScreenHost, type Loc, type Selection } from '@s4/runtime/host';
import { nativeRegistry, ThemeCtx, webLink } from './registry.tsx';

type LocationAdapter = { get(): Loc; set(l: Loc): void; subscribe(fn: () => void): () => void };

function NavLink({ it, current, pattern, theme, nav }: { it: DocNavItem; current: string; pattern: string; theme: Record<string, string>; nav: (l: Loc) => void }) {
  const args = Object.fromEntries(Object.entries(it.args ?? {}).map(([k, v]) => [k, v.replace(/^"|"$/g, '')]));
  const active = !it.href && current === it.route;
  const vertical = pattern !== 'sidebar';
  return (
    <Text
      role="link"
      {...webLink(it.href ?? toHash(it.route!, args), !!it.href)}
      aria-current={active ? 'page' : undefined}
      onPress={() => {
        if (Platform.OS === 'web') return;
        if (it.href) Linking.openURL(it.href);
        else nav({ page: it.route!, args });
      }}
      style={{
        minHeight: 44,
        paddingVertical: 6,
        paddingHorizontal: vertical ? 2 : 10,
        borderRadius: 8,
        textAlign: vertical ? 'center' : 'left',
        fontSize: vertical ? 12 : 16,
        fontFamily: theme['font.family.body'],
        textDecorationLine: 'none',
        color: active ? theme['color.brand.onPrimary'] : theme['color.text.default'],
        backgroundColor: active ? theme['color.brand.primary'] : 'transparent',
        display: 'flex',
        flexDirection: vertical ? 'column' : 'row',
        alignItems: 'center',
        gap: vertical ? 0 : 8,
      } as any}
    >
      <Text aria-hidden style={{ fontSize: 18 }}>
        {ICONS[it.icon] ?? '•'}
      </Text>
      <Text numberOfLines={1}>{it.label}</Text>
    </Text>
  );
}

export function NativeApp({ base, sel, manifest, location }: { base: string; sel: Selection; manifest: ClientManifest; location: LocationAdapter }) {
  const { width, height } = useWindowDimensions();
  const registry = useMemo(() => nativeRegistry(manifest.blocks), [manifest]);
  const st = useScreenHost({ base, sel, width, registry, home: 'page.home', location, openLink: (h) => Linking.openURL(h) });
  const [moreOpen, setMoreOpen] = useState(false);
  if (st.status === 'loading') return <View aria-busy testID="state-loading" />;
  if (st.status === 'error') return <Text role="alert">{st.message}</Text>;
  if (st.status === 'update')
    return (
      <View testID="state-ready" style={{ padding: 16 }}>
        <View role="main">
          <Text role="alert">{st.doc.text}</Text>
        </View>
      </View>
    );
  const { doc, theme, ctx } = st;
  const pattern = doc.nav.pattern;
  const current = doc.route === 'page.home' ? doc.page : doc.route;
  const nav = (l: Loc) => location.set(l);
  const side = pattern === 'rail' ? LAYOUT.nav.rail : pattern === 'sidebar' ? LAYOUT.nav.sidebar : 0;
  const ungrouped = doc.nav.items.filter((i) => !i.group || pattern === 'bottom-tabs');
  const navView = (
    <View
      role="navigation"
      aria-label={doc.strings['runtime.main_nav'] ?? 'Main'}
      style={
        pattern === 'bottom-tabs'
          ? ({ position: Platform.OS === 'web' ? 'fixed' : 'absolute', left: 0, right: 0, bottom: 0, backgroundColor: theme['color.surface.raised'], borderTopWidth: 1, borderColor: theme['color.surface.border'] } as any)
          : { width: side, paddingVertical: 16, paddingHorizontal: pattern === 'rail' ? 4 : 8, backgroundColor: theme['color.surface.raised'], borderRightWidth: 1, borderColor: theme['color.surface.border'] }
      }
    >
      <View role="list" style={pattern === 'bottom-tabs' ? { flexDirection: 'row' } : undefined}>
        {ungrouped.map((it) => (
          <View role="listitem" key={it.id} style={pattern === 'bottom-tabs' ? { flex: 1, minWidth: 0 } : undefined}>
            <NavLink it={it} current={current} pattern={pattern} theme={theme} nav={nav} />
          </View>
        ))}
        {doc.nav.more.length > 0 && (
          <View role="listitem" style={{ flex: 1 }}>
            <Pressable role="button" aria-expanded={moreOpen} onPress={() => setMoreOpen(!moreOpen)} style={{ minHeight: 44, alignItems: 'center', justifyContent: 'center' }}>
              <Text aria-hidden style={{ fontSize: 18 }}>
                ⋯
              </Text>
              <Text style={{ fontSize: 12 }}>{doc.strings['runtime.more']}</Text>
            </Pressable>
          </View>
        )}
      </View>
      {pattern !== 'bottom-tabs' &&
        doc.nav.groups
          .filter((g) => doc.nav.items.some((i) => i.group === g.id))
          .map((g) => (
            <View key={g.id} role="group" aria-label={g.label}>
              <Text style={{ marginTop: 16, marginBottom: 4, marginHorizontal: 10, fontSize: 14, color: theme['color.text.muted'], textTransform: 'uppercase' }}>{g.label}</Text>
              <View role="list">
                {doc.nav.items
                  .filter((i) => i.group === g.id)
                  .map((it) => (
                    <View role="listitem" key={it.id}>
                      <NavLink it={it} current={current} pattern={pattern} theme={theme} nav={nav} />
                    </View>
                  ))}
              </View>
            </View>
          ))}
      {moreOpen && (
        <View role="list">
          {doc.nav.more.map((it) => (
            <View role="listitem" key={it.id}>
              <NavLink it={it} current={current} pattern={pattern} theme={theme} nav={nav} />
            </View>
          ))}
        </View>
      )}
    </View>
  );
  const qa = doc.nav.quick_actions;
  return (
    <ThemeCtx.Provider value={theme}>
      <View testID="state-ready" style={{ flex: 1, width: '100%', flexDirection: pattern === 'bottom-tabs' ? 'column' : 'row', minHeight: height, backgroundColor: theme['color.surface.base'] }}>
        {pattern !== 'bottom-tabs' && navView}
        <ScrollView style={{ flex: 1 }} contentContainerStyle={{ padding: LAYOUT.pad, paddingBottom: pattern === 'bottom-tabs' ? 88 : LAYOUT.pad }}>
          <View role="banner" style={{ flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'space-between', alignItems: 'center', gap: 12, marginBottom: 12 }}>
            <Text role="heading" aria-level={1} style={{ fontSize: parseFloat(theme['font.size.title']), fontWeight: '700', color: theme['color.text.default'], fontFamily: theme['font.family.body'] }}>
              {doc.title}
            </Text>
            {pattern !== 'bottom-tabs' && qa.length > 0 && (
              <View style={{ flexDirection: 'row', gap: 8 }}>
                {qa.map((a, i) => (
                  <Pressable key={i} role="button" onPress={() => ctx.run(a)} style={{ minHeight: 44, paddingHorizontal: 14, justifyContent: 'center', borderRadius: 8, backgroundColor: theme['color.brand.primary'] }}>
                    <Text style={{ color: theme['color.brand.onPrimary'], fontSize: 16 }}>{a.kind === 'command' ? a.label : ''}</Text>
                  </Pressable>
                ))}
              </View>
            )}
          </View>
          <View role="main">{ctx.render(doc.root)}</View>
          {st.toast && <Text role="status">{st.toast}</Text>}
        </ScrollView>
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
