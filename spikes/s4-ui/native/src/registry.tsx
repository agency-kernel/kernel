// Native registry: React Native components for the same primitives and blocks, same prop contracts.
// Roles and names are set explicitly so the accessibility tree matches the web renderer's.
import { Component, createContext, useContext, useState, type ComponentType, type ReactNode } from 'react';
import { PageScrollView } from './scroll/PageScroll.tsx';
import { ActivityIndicator, KeyboardAvoidingView, Linking, Platform, Pressable, StyleSheet, View, type ViewStyle } from 'react-native';
import { Icon } from './theme/Icon.tsx';
import { familyFor, Text, TextInput, type Theme, ThemeCtx } from './text.tsx';
import type { DocAction, DocNode } from '@s4/schema';
import { blankValue, bothTimes, reportCrash, sectionCount, activePreset, cardBadgeFormat, celBool, columnValue, fieldLabel, fieldOf, formatOf, formatValue, getPath, interpolate, LAYOUT, minutesInput, minutesOf, minutesText, pillTone, presetState, toneOf, toneValue, type FormatOptions, type Row } from '@s4/runtime';
import { bindingResult, drawerWording, toHash, useBinding, useHoldPopups, WordedBy, type NodeProps, type Registry, type RenderCtx, useRepeatRows } from '@s4/runtime/host';
import { Overlay } from './overlay';
import { NativeFilterPanel } from '../../web/src/blocks/filter-panel/native.tsx';
import { NativeTimeframe } from '../../web/src/blocks/timeframe/native.tsx';
import { NativePageHeader } from '../../web/src/blocks/page-header/native.tsx';
import { NativeWidgetCard } from '../../web/src/blocks/widget-card/native.tsx';
import { NativeModeSwitch } from '../../web/src/blocks/mode-switch/native.tsx';
import { NativeBulkBar } from '../../web/src/blocks/bulk-bar/native.tsx';
import { NativeImport } from '../../web/src/blocks/import/native.tsx';
import { NativeWeeklyGrid } from '../../web/src/blocks/weekly-grid/native.tsx';
import { NativeOrder } from '../../web/src/blocks/order/native.tsx';
import { NativeCompare } from '../../web/src/blocks/compare/native.tsx';
import { NativeContactProof } from '../../web/src/blocks/contact-proof/native.tsx';
import { NativeQuiz } from '../../web/src/blocks/quiz/native.tsx';
import { timed } from '../../web/src/blocks/notice/timed.tsx';
import { useMeta } from './blocks/kit.tsx';
import { NativeBoard } from '../../web/src/blocks/board/native.tsx';
import { NativeMediaCards } from '../../web/src/blocks/media-card/native.tsx';
import { NativeChooser } from '../../web/src/blocks/chooser/native.tsx';
import { MINUTES_WIDGET, REPEAT_ITEM, SEGMENTED_WIDGET } from '@s4/schema';
import { segmentedFits } from '../../web/src/blocks/segmented/logic.ts';
import { NativeSegmented } from '../../web/src/blocks/segmented/native.tsx';
import { buttonShape, pillBox, stateFill } from './button-shape.ts';
import { color } from './theme/portable.ts';
import { headingType } from './heading-type.ts';
import { tabShape } from './tab-shape.ts';
import { drawerFrame, SHEET } from './drawer-sheet.ts';
import { initialView } from '../../web/src/calendar-views.ts';
import { RECORDS_BLOCKS, RECORDS_ONLY_BLOCKS } from './blocks/index.ts';
import { NativeMedia } from '../../web/src/blocks/media/native.tsx';
import { NativePersonalGrid } from './dashboard.tsx';

export { Icon, ThemeCtx, type Theme };
const px = (v: string | undefined, d: number) => (v ? parseFloat(v) : d);
/** Touch build: targets never below 44 pt whatever the density (ADR 012 point 5). */
export function useT() {
  const t = useContext(ThemeCtx);
  const touch = px(t['target.min.touch'], 44);
  return {
    t,
    c: (k: string) => t[`color.${k}`],
    space: (n: number) => px(t[`space.${n}`], n * 4),
    control: Math.max(px(t['control.height.md'], 40), touch),
    // a device is touch at every size class: body text never below the touch floor (G-THEME-12)
    font: Math.max(px(t['font.size.body'], 16), px(t['font.min.touch'], 16)),
    small: px(t['font.size.small'], 14),
    title: px(t['font.size.title'], 22),
    family: familyFor(t['font.family.body']),
    /** A display figure's family (G-THEME-8): `tile.value.family`, which defaults to `font.family.accent`. */
    figure: familyFor(t['tile.value.family'] ?? t['font.family.body']),
    radius: px(t['radius.card'], 8),
  };
}

export function Txt({ children, style, role, level }: { children: ReactNode; style?: any; role?: 'heading'; level?: number }) {
  const th = useT();
  return (
    <Text role={role} aria-level={level} style={[{ color: th.c('text.default'), fontSize: th.font, fontFamily: th.family }, style]}>
      {children}
    </Text>
  );
}
export const H = ({ level, children }: { level: number; children: ReactNode }) => {
  const th = useT();
  const size = level === 2 ? th.font * 1.1 : th.font;
  return (
    <Txt role="heading" level={level} style={{ fontSize: size, ...headingType(th.t, 'section', size), marginBottom: 8, color: th.c('text.heading') }}>
      {children}
    </Txt>
  );
};

/** react-native-web renders a Text with `href` as an anchor; on iOS/Android these props are absent. */
export function webLink(href: string, external: boolean): object {
  return Platform.OS === 'web' ? { href, ...(external ? { hrefAttrs: { target: '_blank', rel: 'noopener noreferrer' } } : {}) } : {};
}

export function Link({ to, children, ctx }: { to: { route: string; args: Record<string, string> } | { href: string }; children: ReactNode; ctx: RenderCtx }) {
  const th = useT();
  const href = 'href' in to ? to.href : toHash(to.route, to.args);
  return (
    <Text
      role="link"
      {...webLink(href, 'href' in to)}
      onPress={(e: any) => {
        if (Platform.OS === 'web' && !('href' in to)) return; // the anchor navigates (hash)
        if ('href' in to) Platform.OS !== 'web' && Linking.openURL(to.href);
        else (e?.preventDefault?.(), ctx.navigate(to.route, to.args));
      }}
      style={{ color: th.c('brand.primary'), textDecorationLine: 'underline', fontSize: th.font, fontFamily: th.family }}
    >
      {children}
    </Text>
  );
}

/** What the theme draws over a control under a pointer or a finger; the first child of a Pressable's own. */
export function StateFill({ at, disabled, radius }: { at: { pressed?: boolean; hovered?: boolean }; disabled?: boolean; radius?: number }) {
  const fill = stateFill(useT().t, { ...at, disabled });
  return fill ? <View testID="state-fill" pointerEvents="none" style={{ position: 'absolute', inset: 0, borderRadius: radius, backgroundColor: color(fill, { strict: false }) }} /> : null;
}

export function Btn({ label, name, onPress, disabled, primary, danger, pressed, expanded, role, tone, busy }: { label: string; /** The accessible name, when the label alone does not say which one. */ name?: string; onPress?: () => void; disabled?: boolean; primary?: boolean; danger?: boolean; pressed?: boolean; expanded?: boolean; role?: 'button' | 'radio' | 'tab'; tone?: string; /** Its action is running. */ busy?: boolean }) {
  const th = useT();
  // a button that opens a fold says expanded, not pressed (as the web's aria-expanded): drawn on while open
  const on = primary || pressed || expanded;
  const shape = buttonShape(th.t, on ? 'primary' : 'default');
  // an action's tone (native draws no icons yet, so an icon action stays a text button): its colour on the border and label
  const toned = tone && !on ? toneValue(toneOf(tone), th.t) : undefined;
  const ink = primary ? th.t['button.primary.text'] : on ? th.t['choice.picked.text'] : (toned ?? (danger ? th.c('status.danger') : th.t['button.text']));
  const ring = busy ? px(th.t['state.busy'], 0) : 0;
  return (
    <Pressable
      role={role ?? 'button'}
      aria-label={name}
      disabled={disabled}
      aria-disabled={disabled || undefined}
      aria-busy={busy || undefined}
      aria-pressed={(role === undefined || role === 'button') && expanded === undefined ? pressed : undefined}
      aria-expanded={expanded}
      aria-checked={role === 'radio' ? !!pressed : undefined}
      aria-selected={role === 'tab' ? !!pressed : undefined}
      onPress={() => !disabled && onPress?.()}
      style={{
        minHeight: th.control,
        minWidth: 44,
        ...shape.box,
        borderWidth: 1,
        borderColor: on ? 'transparent' : (toned ?? th.t['button.border']),
        backgroundColor: primary ? th.t['button.primary.background'] : on ? th.t['choice.picked.background'] : th.t['button.background'],
        justifyContent: 'center',
        alignItems: 'center',
        opacity: disabled ? 0.45 : 1,
        flexDirection: 'row',
      }}
    >
      {(at) => (
        <>
          <StateFill at={at} disabled={disabled} radius={shape.box.borderRadius} />
          {ring > 0 ? <ActivityIndicator size={ring} color={ink} style={{ marginEnd: th.space(2) }} /> : null}
          <Text style={{ color: ink, fontSize: th.font, fontFamily: th.family, flexShrink: 1, ...shape.label }}>{label}</Text>
        </>
      )}
    </Pressable>
  );
}

export function scopeArgs(args: Record<string, string> | undefined, ctx: RenderCtx, row?: Row) {
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(args ?? {})) out[k] = String((/^"[^"]*"$/.test(v) ? v.slice(1, -1) : getPath({ ...ctx.scope, row }, v)) ?? '');
  return out;
}
export function ActionBtn({ a, ctx, row }: { a: DocAction; ctx: RenderCtx; row?: Row }) {
  // G-PCL-25: every action's `show_if` holds before it shows (a route or a link too, not only a command)
  if ('show_if' in a && a.show_if && !celBool(a.show_if, { ...ctx.scope, row })) return null;
  if (a.kind === 'link') return <Link ctx={ctx} to={{ href: a.href }}>{a.label}</Link>;
  if (a.kind === 'route') return <Link ctx={ctx} to={{ route: a.route, args: scopeArgs(a.args, ctx, row) }}>{a.label ?? a.route}</Link>;
  // k-list-refresh: reads the named blocks again
  if (a.kind === 'refresh') return <Btn label={a.label} onPress={() => ctx.run(a)} />;
  if (a.kind !== 'command') return null;
  const enabled = row ? row.can?.[a.command] === true : ctx.api.decide('command', a.command);
  return <Btn label={a.label} disabled={!enabled} danger={a.confirm?.danger} onPress={() => ctx.run(a, row ? { row } : undefined)} />;
}
export const RowActions = ({ children }: { children: ReactNode }) => <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 8 }}>{children}</View>;

export function Card({ children, style }: { children: ReactNode; style?: ViewStyle }) {
  const th = useT();
  return <View style={[{ backgroundColor: th.c('surface.raised'), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, padding: th.space(4), minWidth: 0 }, style]}>{children}</View>;
}

// ---------------- primitives
const Stack = ({ node, ctx }: NodeProps) => <View style={{ gap: LAYOUT.gap, minWidth: 0 }}>{node.children.map((c: DocNode) => ctx.render(c))}</View>;

/** 12-column grid = flex-wrap row with computed widths; same cell widths as the CSS grid. */
// k-dashboard-personal: a grid that declares `personal` shows the person's own layout (native/src/dashboard.tsx)
const Grid = ({ node, ctx }: NodeProps) => (node.personal ? <NativePersonalGrid node={node} ctx={ctx} /> : <PlainGrid node={node} ctx={ctx} />);

function PlainGrid({ node, ctx }: NodeProps) {
  const [w, setW] = useState(0);
  const rowsOf = useRepeatRows(ctx);
  const g = LAYOUT.gap;
  const cellW = (span: number) => (w ? ((w - 11 * g) / 12) * span + (span - 1) * g : `${(span / 12) * 100}%`);
  const cells: ReactNode[] = [];
  for (const c of node.children) {
    if (c.type === 'repeat') {
      rowsOf(c).forEach(({ key, row }) =>
        cells.push(
          <View key={`${c.id}-${key}`} style={{ width: cellW(c.span ?? 12) as any, minWidth: 0 }}>
            {ctx.render(c.template, { [REPEAT_ITEM]: row })}
          </View>,
        ),
      );
    } else
      cells.push(
        <View key={c.id} style={{ width: cellW(c.span ?? 12) as any, minWidth: 0 }}>
          {ctx.render(c)}
        </View>,
      );
  }
  return (
    <View onLayout={(e) => setW(e.nativeEvent.layout.width)} style={{ flexDirection: 'row', flexWrap: 'wrap', columnGap: g, rowGap: g }}>
      {cells}
    </View>
  );
}

/** `chosen`/`choose`: the active tab held outside (tab presets: in the address), else here. */
function TabsView({ id, tabs, scroll, chosen, choose }: { id: string; tabs: { id: string; label: string; content: () => ReactNode }[]; scroll?: boolean; chosen?: number; choose?: (i: number) => void }) {
  const [own, setOwn] = useState(0);
  const th = useT();
  const active = chosen ?? own;
  const setActive = choose ?? setOwn;
  const cur = Math.min(active, tabs.length - 1);
  return (
    <View>
      <View role="tablist" style={{ flexDirection: 'row', gap: 4, borderBottomWidth: 1, ...tabShape(th.t, false).strip, marginBottom: 12, overflow: scroll ? 'scroll' : 'visible' } as any}>
        {tabs.map((t, i) => (
          <Pressable
            key={t.id}
            role="tab"
            nativeID={`tab-${id}-${t.id}`}
            aria-selected={i === cur}
            aria-controls={`panel-${id}`}
            onPress={() => setActive(i)}
            style={{ minHeight: th.control, justifyContent: 'center', ...tabShape(th.t, i === cur).box }}
          >
            {(at) => (
              <>
                <StateFill at={at} />
                <Text style={{ fontSize: th.font, fontFamily: th.family, ...tabShape(th.t, i === cur).label }}>{t.label}</Text>
              </>
            )}
          </Pressable>
        ))}
      </View>
      <View role="tabpanel" nativeID={`panel-${id}`} aria-labelledby={`tab-${id}-${tabs[cur].id}`}>
        {tabs[cur].content()}
      </View>
    </View>
  );
}
/** Tabs as filter presets over one table (G64): each preset renders the node's one tab, its table filtered by the
 * preset; the preset is in the address (the node's id). */
function PresetTabs({ node, ctx }: NodeProps) {
  const params = (ctx.scope.params ?? {}) as Record<string, string>;
  const cur = activePreset(node.presets, node.id, params);
  const inner = ctx.derive ? ctx.derive({ state: presetState(node.presets, cur, ctx.state) }) : ctx;
  const items: any[] = node.presets.items;
  const body = () => <View style={{ gap: LAYOUT.gap }}>{node.tabs[0].children.map((c: DocNode) => inner.render(c))}</View>;
  return (
    <TabsView
      id={node.id}
      scroll={node.variant === 'scroll'}
      tabs={items.map((p) => ({ id: p.id, label: p.label, content: body }))}
      chosen={items.findIndex((p) => p.id === cur.id)}
      choose={(i) => ctx.navigate(ctx.doc.route, { ...params, [node.id]: items[i].id })}
    />
  );
}
const Tabs = ({ node, ctx }: NodeProps) => node.presets ? <PresetTabs node={node} ctx={ctx} /> : (
  <TabsView id={node.id} scroll={node.variant === 'scroll'} tabs={node.tabs.map((t: any) => ({ id: t.id, label: t.label, content: () => <View style={{ gap: LAYOUT.gap }}>{t.children.map((c: DocNode) => ctx.render(c))}</View> }))} />
);
const Split = ({ node, ctx }: NodeProps) => {
  const pane = (list: DocNode[], flex?: number) => <View style={{ gap: LAYOUT.gap, flex, flexBasis: flex ? 0 : undefined, minWidth: 0 }}>{list.map((c) => ctx.render(c))}</View>;
  if (node.collapse === 'tabs')
    return (
      <TabsView
        id={node.id}
        tabs={[
          { id: 'primary', label: node.labels.primary, content: () => pane(node.primary) },
          { id: 'secondary', label: node.labels.secondary, content: () => pane(node.secondary) },
        ]}
      />
    );
  if (node.collapse === 'stack') return pane([...node.primary, ...node.secondary]);
  return (
    <View style={{ flexDirection: 'row', gap: LAYOUT.gap, alignItems: 'flex-start' }}>
      {pane(node.primary, node.ratio[0])}
      {pane(node.secondary, node.ratio[1])}
    </View>
  );
};
/** Drawer region: shown while the route argument `open_on` is set, with a link to its `close` route; nothing at all
 *  while closed (the web renderer's Drawer, records-blocks.tsx). On a device it opens as a sheet (a system modal over
 *  the whole screen; back and swipe-down go to `close`), in a browser as a fixed overlay (drawer-sheet.ts, G44). */
/** G-PCL-19: a form's pinned submit button, drawn at the foot of the drawer the form is in. */
export type DrawerFootButton = { label: string; disabled: boolean; press(): void };
const DrawerFoot = createContext<((b: DrawerFootButton | null) => void) | null>(null);
/** The drawer's foot for a form that pins its submit bar (`submit_bar: pinned`); null outside a drawer or unpinned. */
export function useDrawerFoot(pinned: boolean) {
  const set = useContext(DrawerFoot);
  return pinned ? set : null;
}

function Drawer({ node, ctx, body }: { node: any; ctx: RenderCtx; body: ReactNode }) {
  const th = useT();
  const [foot, setFoot] = useState<DrawerFootButton | null>(null);
  const params = (ctx.scope.params ?? {}) as Record<string, string>;
  useHoldPopups(!!params[node.drawer.open_on]); // ADR 036: one system modal at a time
  if (!params[node.drawer.open_on]) return null;
  const close = node.drawer.close;
  // the fields scroll above a pinned submit bar; on a phone the keyboard pushes the bar up rather than covering it
  const content = (
    <DrawerFoot.Provider value={setFoot}>
      <KeyboardAvoidingView behavior={Platform.OS === 'ios' ? 'padding' : undefined} style={{ flex: 1 }}>
        <PageScrollView style={{ flex: 1 }} contentContainerStyle={{ padding: LAYOUT.pad, gap: LAYOUT.gap }} label={ctx.s('state.loading', 'Loading')}>
          <View style={{ alignItems: 'flex-end' }}>
            <Link ctx={ctx} to={{ route: close.route, args: scopeArgs(close.args, ctx) }}>
              {ctx.s('region.close_drawer', 'Close')}
            </Link>
          </View>
          {/* G-PCL-16: the drawer's blocks word values as the list that opened it */}
          <WordedBy wording={drawerWording(ctx, node.drawer.open_on)}>{body}</WordedBy>
        </PageScrollView>
        {foot ? (
          <View testID="drawer-foot" style={{ padding: LAYOUT.pad, borderTopWidth: 1, borderColor: th.c('surface.border'), backgroundColor: th.c('surface.base') }}>
            <Btn label={foot.label} primary disabled={foot.disabled} onPress={foot.press} />
          </View>
        ) : null}
      </KeyboardAvoidingView>
    </DrawerFoot.Provider>
  );
  const frame = drawerFrame(Platform.OS);
  if (frame.kind === 'sheet')
    return (
      <SHEET.Modal visible animationType={frame.animationType} presentationStyle={frame.presentationStyle} onRequestClose={() => ctx.navigate(close.route, scopeArgs(close.args, ctx))}>
        <View role="dialog" aria-modal aria-label={node.label} style={{ flex: 1, backgroundColor: th.c('surface.base') }}>
          {content}
        </View>
      </SHEET.Modal>
    );
  return (
    <Overlay>
      <View
        role="dialog"
        aria-modal
        aria-label={node.label}
        style={{ position: Platform.OS === 'web' ? 'fixed' : 'absolute', top: 0, left: 0, right: 0, bottom: 0, zIndex: 10, backgroundColor: th.c('surface.base') } as any}
      >
        {content}
      </View>
    </Overlay>
  );
}

/** A registry icon before what it belongs to; an unknown name leaves that alone. */
export function WithIcon({ name, color, children }: { name?: string; color?: string; children: ReactNode }) {
  const th = useT();
  return (
    <View style={{ flexDirection: 'row', alignItems: 'center', gap: th.space(1) }}>
      <Icon name={name} color={color} />
      <View style={{ flexShrink: 1 }}>{children}</View>
    </View>
  );
}

/** A tile's icon in its tokens (`tile.icon.*`), as the web's: its size and colour, on a square when the theme gives it one. */
export function TileIcon({ name }: { name?: string }) {
  const th = useT();
  const k = (part: string) => th.t[`tile.icon.${part}`];
  const [size, color, backgroundColor] = [px(k('size'), 24), k('icon'), k('background')];
  const box = { alignSelf: 'flex-start', backgroundColor, padding: px(k('padding'), 0), borderRadius: px(k('radius'), 0) } as const;
  return name ? <View style={box}><Icon name={name} size={size} color={color} /></View> : null;
}

/** G-PCL-10: a region's label drawn as its section title (the section-title tokens), its icon and its query's total. */
export function SectionTitle({ node, ctx }: NodeProps) {
  const th = useT();
  const k = (name: string) => th.t[`section.title.${name}`];
  const tr = k('transform');
  // as the web's: the theme's small radius and strong weight; the stripe on the start side (right in right-to-left)
  const radius = px(th.t['radius.sm'], 4);
  return (
    <View style={{ flexDirection: 'row', alignItems: 'center', gap: th.space(2), paddingVertical: th.space(1), paddingHorizontal: th.space(2), backgroundColor: k('background'), borderStartWidth: 4, borderStartColor: k('stripe') ?? 'transparent', borderRadius: radius }}>
      {node.title.icon ? (
        <View style={{ padding: th.space(1), borderRadius: radius, backgroundColor: k('icon.background') }}>
          <Icon name={node.title.icon} color={k('text')} />
        </View>
      ) : null}
      <Txt role="heading" level={2} style={{ fontWeight: (th.t['font.weight.strong'] ?? '600') as any, color: k('text') ?? th.c('text.heading'), textTransform: ['uppercase', 'capitalize', 'lowercase'].includes(tr) ? tr : 'none' }}>
        {node.label}
      </Txt>
      {node.title.count ? <SectionCount query={node.title.count.query} ctx={ctx} /> : null}
    </View>
  );
}
function SectionCount({ query, ctx }: { query: string; ctx: RenderCtx }) {
  const th = useT();
  const n = sectionCount(useBinding({}, ctx, undefined, query).res);
  return n === undefined ? null : <Txt style={{ color: th.c('text.muted') }}>{formatValue(n, 'integer', ctx.locale)}</Txt>;
}

function Region({ node, ctx }: NodeProps) {
  const [open, setOpen] = useState(node.collapsible ? !node.collapsible.collapsed : false);
  const inner = <View style={{ gap: LAYOUT.gap }}>{node.children.map((c: DocNode) => ctx.render(c))}</View>;
  const body = node.title ? (
    <View style={{ gap: LAYOUT.gap }}>
      <SectionTitle node={node} ctx={ctx} />
      {inner}
    </View>
  ) : (
    inner
  );
  if (node.drawer) return <Drawer node={node} ctx={ctx} body={body} />;
  // G27, as on web: a disclosure button; folded children are not drawn, so their blocks query only once opened
  if (node.collapsible)
    return (
      <View role="region" aria-label={node.label} style={{ minWidth: 0 }}>
        <Pressable role="button" aria-expanded={open} onPress={() => setOpen(!open)} style={{ minHeight: 44, justifyContent: 'center' }}>
          <Txt>{node.collapsible.label}</Txt>
        </Pressable>
        {open && body}
      </View>
    );
  return (
    <View role="region" aria-label={node.label} style={{ minWidth: 0 }}>
      {node.collapse === 'sheet' ? (
        <>
          <Pressable role="button" aria-expanded={open} onPress={() => setOpen(!open)} style={{ minHeight: 44, justifyContent: 'center' }}>
            <Txt>{interpolate(ctx.s(open ? 'region.close' : 'region.open'), { label: node.label })}</Txt>
          </Pressable>
          {open && body}
        </>
      ) : (
        body
      )}
    </View>
  );
}
const Repeat = ({ node, ctx }: NodeProps) => {
  const rowsOf = useRepeatRows(ctx);
  return <View style={{ gap: LAYOUT.gap }}>{rowsOf(node).map(({ key, row }) => <View key={key}>{ctx.render(node.template, { [REPEAT_ITEM]: row })}</View>)}</View>;
};

// ---------------- formats (runtime/src/registry/formats.ts): the text from the registry, a tone colour for pills
/** The options a document gives every format: the tenant's declared currency, a column's value -> tone map. */
export function fmtOpts(ctx: RenderCtx, tones?: unknown, steps?: unknown): FormatOptions {
  const cur = (ctx.doc as any)?.settings?.currency;
  return { ...bothTimes(ctx.doc), ...(typeof cur === 'string' ? { currency: cur } : {}), ...(tones && typeof tones === 'object' && !Array.isArray(tones) ? { tones: tones as Record<string, string> } : {}), ...(Array.isArray(steps) ? { steps } : {}) };
}
/** A pill: its text in its tone's colour (the theme value of the tone's token); plain text when unknown. */
export function Pill({ v, ctx, tones, format = 'pill' }: { v: unknown; ctx: RenderCtx; tones?: unknown; format?: string }) {
  const th = useT();
  const o = fmtOpts(ctx, tones);
  // the tone is the pill's; the text may take another format (a card badge in its column's format, G-UX-5)
  const word = <Txt style={{ fontSize: th.small, color: toneValue(pillTone(v, o), th.t) }}>{formatValue(v, format, ctx.locale, o)}</Txt>;
  const box = pillBox(th.t, pillTone(v, o));
  return box ? <View style={box}>{word}</View> : word;
}

// ---------------- blocks
function cellText(row: Row, col: any, ctx: RenderCtx) {
  // a range column reads its two fields (G-PCB-3), any other its one
  const v = columnValue(row, col);
  const fmt = typeof col === 'string' ? undefined : col.format;
  return formatValue(v, fmt, ctx.locale, typeof col === 'string' ? fmtOpts(ctx) : fmtOpts(ctx, col.tone_map ?? col.tones, col.steps));
}
/** A table cell: pills in their tone, everything else as its text. */
function CellView({ row, col, ctx, main }: { row: Row; col: any; ctx: RenderCtx; main?: ReactNode }) {
  const th = useT();
  const fmt = typeof col === 'string' ? undefined : col.format;
  const value = main ?? (formatOf(fmt)?.render === 'pill' ? <Pill v={getPath(row, fieldOf(col))} ctx={ctx} tones={col.tone_map ?? col.tones} /> : <Txt>{cellText(row, col, ctx)}</Txt>);
  if (typeof col === 'string' || (!col.icon && !col.secondary)) return value;
  // Cells (Phase 1): an icon before the value and a muted second line from another field.
  return (
    <View style={{ gap: 2 }}>
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: th.space(1) }}>
        <Icon name={col.icon} />
        {value}
      </View>
      {col.secondary && !blankValue(getPath(row, col.secondary)) ? <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{formatValue(getPath(row, col.secondary), undefined, ctx.locale, fmtOpts(ctx))}</Txt> : null}
    </View>
  );
}
function Table({ node, ctx }: NodeProps) {
  const p = node.props;
  const th = useT();
  const [w, setW] = useState<number | null>(null);
  const res = bindingResult(p, ctx);
  const cols: any[] = p.columns;
  const acts: DocAction[] = p.row_actions ?? [];
  const link = (row: Row) => (p.row_action?.kind === 'route' ? { route: p.row_action.route, args: scopeArgs(p.row_action.args, ctx, row) } : null);
  const label = (c: any) => fieldLabel(ctx.doc.strings, fieldOf(c), typeof c === 'string' ? undefined : c.label);
  const fmtOf = (f: string) => cols.find((c) => fieldOf(c) === f)?.format;
  // the block adapts to its own measured width (web uses a container query for the same rule)
  const cards = p.collapse === 'cards' && w !== null && w < LAYOUT.cardsBelow;
  const cellPad = { paddingVertical: th.space(2), paddingHorizontal: th.space(2), flex: 1, minWidth: 0 };
  const inner = w === null ? null : res.rows.length === 0 ? (
    <Txt>{ctx.s('table.empty')}</Txt>
  ) : cards ? (
    <View role="list" style={{ gap: 8 }}>
      {res.rows.map((row) => {
        const card = p.card ?? { title: fieldOf(cols[0]), meta: cols.slice(1).map(fieldOf) };
        const title = formatValue(getPath(row, card.title), fmtOf(card.title), ctx.locale, fmtOpts(ctx));
        const l = link(row);
        return (
          <View role="listitem" key={row.id ?? JSON.stringify(row)} style={{ backgroundColor: th.c('surface.base'), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, padding: th.space(3), gap: 4 }}>
            {l ? <Link ctx={ctx} to={l}>{title}</Link> : <Txt style={{ fontWeight: '600' }}>{title}</Txt>}
            {card.meta && <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{card.meta.map((m: string) => formatValue(getPath(row, m), fmtOf(m), ctx.locale, fmtOpts(ctx))).join(' · ')}</Txt>}
            {card.badge && <Pill v={getPath(row, card.badge)} ctx={ctx} tones={card.tones} format={cardBadgeFormat(card.badge, cols, null)} />}
            {acts.length > 0 && <RowActions>{acts.map((a, i) => <ActionBtn key={i} a={a} ctx={ctx} row={row} />)}</RowActions>}
          </View>
        );
      })}
    </View>
  ) : (
    <View role="table">
      <View role="rowgroup">
        <View role="row" style={{ flexDirection: 'row', borderBottomWidth: 1, borderColor: th.c('surface.border') }}>
          {cols.map((c) => (
            <View role="columnheader" key={fieldOf(c)} style={cellPad}>
              <Txt style={{ fontWeight: '700' }}>{label(c)}</Txt>
            </View>
          ))}
          {acts.length > 0 && (
            <View role="columnheader" style={cellPad}>
              <Txt style={{ fontWeight: '700' }}>{ctx.s('table.actions')}</Txt>
            </View>
          )}
        </View>
      </View>
      <View role="rowgroup">
        {res.rows.map((row) => (
          <View role="row" key={row.id ?? JSON.stringify(row)} style={{ flexDirection: 'row', borderBottomWidth: 1, borderColor: th.c('surface.border') }}>
            {cols.map((c, i) => (
              <View role="cell" key={fieldOf(c)} style={cellPad}>
                {i === 0 && link(row) ? <CellView row={row} col={c} ctx={ctx} main={<Link ctx={ctx} to={link(row)!}>{cellText(row, c, ctx)}</Link>} /> : <CellView row={row} col={c} ctx={ctx} />}
              </View>
            ))}
            {acts.length > 0 && (
              <View role="cell" style={cellPad}>
                <RowActions>{acts.map((a, i) => <ActionBtn key={i} a={a} ctx={ctx} row={row} />)}</RowActions>
              </View>
            )}
          </View>
        ))}
      </View>
    </View>
  );
  return (
    <Card>
      <View onLayout={(e) => setW(e.nativeEvent.layout.width)}>
        {p.title && <H level={2}>{p.title}</H>}
        {inner}
      </View>
    </Card>
  );
}

function Detail({ node, ctx }: NodeProps) {
  const p = node.props;
  const th = useT();
  const row = bindingResult(p, ctx).rows[0];
  if (!row) return null;
  const v = (f: any) => formatValue(columnValue(row, f), typeof f === 'string' ? undefined : f.format, ctx.locale, fmtOpts(ctx));
  const actions = node.actions.length > 0 && <RowActions>{node.actions.map((a: DocAction, i: number) => <ActionBtn key={i} a={a} ctx={ctx} row={row} />)}</RowActions>;
  if (p.variant === 'header')
    return (
      <Card style={{ gap: 6 }}>
        <H level={2}>{v(p.title)}</H>
        {p.subtitle && <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{p.subtitle.map((s: string) => formatValue(getPath(row, s), s === 'start' ? 'datetime-short' : undefined, ctx.locale, bothTimes(ctx.doc))).join(' · ')}</Txt>}
        {(p.badges ?? []).map((b: any) => <Pill key={b.field} v={getPath(row, b.field)} ctx={ctx} tones={b.tone_map} />)}
        {actions}
      </Card>
    );
  return (
    <Card style={{ gap: 8 }}>
      {(p.sections ?? []).map((s: any) => (
        <Section key={s.label} label={s.label} collapsed={s.collapsed}>
          <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 8 }}>
            {s.fields.map((f: any) => (
              <View key={fieldOf(f)} style={{ minWidth: 160, flexGrow: 1, flexBasis: 160 }}>
                <Txt style={{ fontSize: th.small, color: th.c('text.muted') }}>{fieldLabel(ctx.doc.strings, fieldOf(f), typeof f === 'string' ? undefined : f.label)}</Txt>
                <Txt>{v(f)}</Txt>
              </View>
            ))}
          </View>
        </Section>
      ))}
      {actions}
    </Card>
  );
}

/** A time of day typed as `HH:MM` (G62): the field holds the minutes once the text reads as a time, null when cleared,
 *  else the text as typed, marked invalid (the server refuses it at the field): never the minutes typed before. */
function NativeMinutes({ label, value, set }: { label: string; value: unknown; set: (v: number | null | string) => void }) {
  const th = useT();
  const [text, setText] = useState(() => minutesText(value) ?? (value == null ? '' : String(value)));
  const invalid = minutesOf(text) === undefined;
  return (
    <TextInput
      aria-label={label}
      aria-invalid={invalid || undefined}
      testID="minutes"
      inputMode="numeric"
      placeholder="HH:MM"
      value={text}
      onChangeText={(t) => {
        setText(t);
        set(minutesInput(t));
      }}
      style={{ minHeight: th.control, borderWidth: 1, borderColor: invalid ? th.c('status.danger') : th.c('surface.border'), borderRadius: th.radius, padding: 8, fontSize: th.font, color: th.c('text.default') }}
    />
  );
}

function FormField({ f, meta, value, set, ctx, id }: { f: any; meta: any; value: any; set: (v: any) => void; ctx: RenderCtx; id: string }) {
  const th = useT();
  const name = fieldOf(f);
  const label = typeof f === 'object' && f.label ? f.label : fieldLabel(ctx.doc.strings, name);
  const widget = typeof f === 'object' ? f.widget : undefined;
  const type = widget === 'checkbox' ? 'boolean' : widget === 'signature-pad' ? 'signature' : meta?.type ?? 'string';
  const lbl = <Txt>{label}</Txt>;
  // B8: the segmented widget when the field asks for it and its list is short (else the radio row below).
  const segOpts = type === 'enum' ? (meta.options ?? []).map((o: string) => ({ value: o, label: ctx.s(`option.${o}`, o) })) : [];
  if (widget === SEGMENTED_WIDGET && segmentedFits(segOpts)) return <View style={{ gap: 4, minWidth: 0 }}>{lbl}<NativeSegmented label={label} options={segOpts} value={value} onChange={set} /></View>;
  // G62: minutes after midnight typed as HH:MM: the integer once it reads as a time, null cleared, else the text.
  if (widget === MINUTES_WIDGET && type === 'int') return <View style={{ gap: 4, minWidth: 0 }}>{lbl}<NativeMinutes label={label} value={value} set={set} /></View>;
  if (type === 'enum')
    return (
      <View style={{ gap: 4, minWidth: 0 }}>
        <Text nativeID={`${id}-l`} style={{ fontSize: th.font, fontFamily: th.family, color: th.c('text.default') }}>
          {label}
        </Text>
        <View role="radiogroup" aria-labelledby={`${id}-l`} style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 6 }}>
          {meta.options.map((o: string) => (
            <Btn key={o} role="radio" label={ctx.s(`option.${o}`, o)} pressed={value === o} onPress={() => set(o)} />
          ))}
        </View>
      </View>
    );
  if (type === 'boolean')
    return (
      <Pressable role="checkbox" aria-checked={!!value} aria-label={label} onPress={() => set(!value)} style={{ flexDirection: 'row', alignItems: 'center', gap: 8, minHeight: 44 }}>
        <View aria-hidden style={{ width: 24, height: 24, borderWidth: 2, borderColor: th.c('text.muted'), borderRadius: 4, backgroundColor: value ? th.c('brand.primary') : 'transparent' }} />
        <Text aria-hidden style={{ fontSize: th.font, fontFamily: th.family, color: th.c('text.default') }}>
          {label}
        </Text>
      </Pressable>
    );
  if (type === 'signature')
    return (
      <View style={{ gap: 4 }}>
        {lbl}
        <Btn label={value ? ctx.s('runtime.signed') : ctx.s('runtime.sign')} pressed={!!value} onPress={() => set(!value)} />
      </View>
    );
  return (
    <View style={{ gap: 4, minWidth: 0 }}>
      {lbl}
      <TextInput
        aria-label={label}
        multiline={type === 'text'}
        numberOfLines={type === 'text' ? 3 : 1}
        value={value ?? ''}
        onChangeText={set}
        style={{ minHeight: th.control, borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, padding: 8, fontSize: th.font, color: th.c('text.default') }}
      />
    </View>
  );
}
function Form({ node, ctx }: NodeProps) {
  const p = node.props;
  const [values, setValues] = useState<Record<string, any>>({});
  const enabled = p.command ? ctx.api.decide('command', p.command) : true;
  const title = p.title ?? '';
  return (
    <Card style={{ gap: 12 }}>
      <View role="form" aria-label={title || node.id} style={{ gap: 12 }}>
        {title ? <H level={2}>{title}</H> : null}
        {p.layout.map((g: any, gi: number) => {
          const fields = g.fields.filter((f: any) => typeof f === 'string' || !f.show_if || celBool(f.show_if, { form: values }));
          const cols = g.columns ?? 1;
          const inner = (
            <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 12 }}>
              {fields.map((f: any) => (
                <View key={fieldOf(f)} style={{ flexBasis: cols === 1 ? '100%' : `${100 / cols - 4}%`, flexGrow: 1, minWidth: 0 }}>
                  <FormField id={`${node.id}-${fieldOf(f)}`} f={f} meta={p.fields_meta?.[fieldOf(f)]} value={values[fieldOf(f)]} set={(v) => setValues({ ...values, [fieldOf(f)]: v })} ctx={ctx} />
                </View>
              ))}
            </View>
          );
          return g.group ? (
            <View key={gi} role="group" aria-label={g.group}>
              <H level={3}>{g.group}</H>
              {inner}
            </View>
          ) : (
            <View key={gi}>{inner}</View>
          );
        })}
        {p.mode === 'filter' ? (
          <Btn label={ctx.s('form.filters')} />
        ) : (
          <Btn primary disabled={!enabled} label={p.submit_label ?? ctx.s(`command.${p.command}`, ctx.s('form.submit'))} onPress={() => p.command && ctx.run({ kind: 'command', command: p.command, label: '', args: p.args })} />
        )}
      </View>
    </Card>
  );
}

export function Tile({ node, ctx }: NodeProps) {
  const p = node.props;
  const th = useT();
  const row = (ctx.scope.item as Row) ?? bindingResult(p, ctx).rows[0];
  if (!row) return null;
  const value = getPath(row, p.value);
  const label = p.label_field ? String(getPath(row, p.label_field)) : p.label;
  const flagged = p.threshold?.danger && celBool(p.threshold.danger, { value }) ? 'danger' : p.threshold?.warn && celBool(p.threshold.warn, { value }) ? 'warning' : 'neutral';
  // Tiles (Phase 1): a threshold that holds wins over the tile's own tone; the accent is the tone token's colour.
  const tone = flagged !== 'neutral' ? flagged : p.tone === undefined ? 'neutral' : toneOf(p.tone);
  // G-PCL-9: the label above the value when the theme says so
  const labelFirst = th.t['tile.label.placement'] === 'before';
  const labelEl = <Txt style={{ color: th.c('text.muted') }}>{label}</Txt>;
  const body = (
    <>
      <TileIcon name={p.icon} />
      {labelFirst ? labelEl : null}
      <Txt style={{ fontSize: 28, fontWeight: '700', fontFamily: th.figure }}>{formatValue(value, p.format, ctx.locale, fmtOpts(ctx))}</Txt>
      {labelFirst ? null : labelEl}
      {p.caption ? <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{p.caption}</Txt> : null}
      {flagged !== 'neutral' && <Txt style={{ fontSize: th.small }}>{ctx.s('runtime.attention')}</Txt>}
    </>
  );
  return (
    <View role="region" aria-label={label} aria-description={typeof p.hint === 'string' ? p.hint : undefined}>
      <Card style={tone !== 'neutral' ? { borderLeftWidth: 4, borderLeftColor: toneValue(toneOf(tone), th.t) } : undefined}>{body}</Card>
    </View>
  );
}

function Calendar({ node, ctx }: NodeProps) {
  const p = node.props;
  const th = useT();
  const res = bindingResult(p, ctx);
  const views: string[] = p.views ?? ['agenda'];
  const [view, setView] = useState(() => initialView(views, p.view));
  const cur = views.includes(view) ? view : initialView(views, p.view);
  const ev = p.event;
  const day = (iso: string) => iso.slice(0, 10);
  const days = [...new Set(res.rows.map((r) => day(getPath(r, ev.start))))].sort();
  const label = (r: Row) => `${formatValue(getPath(r, ev.start), 'time', ctx.locale)}–${formatValue(getPath(r, ev.end), 'time', ctx.locale)} ${getPath(r, ev.title)}${ev.resource ? ` · ${getPath(r, ev.resource)}` : ''}`;
  const canCreate = p.create && ctx.api.decide('command', p.create.command);
  let body: ReactNode;
  if (cur === 'resources') {
    const resources = [...new Set(res.rows.map((r) => String(getPath(r, ev.resource))))].sort();
    const cell = { flex: 1, minWidth: 0, padding: th.space(2) };
    body = (
      <View role="table">
        <View role="rowgroup">
          <View role="row" style={{ flexDirection: 'row' }}>
            <View role="columnheader" style={cell}>
              <Txt style={{ fontWeight: '700' }}>{ctx.s('calendar.resources')}</Txt>
            </View>
            {days.map((d) => (
              <View role="columnheader" key={d} style={cell}>
                <Txt style={{ fontWeight: '700' }}>{formatValue(d, 'date', ctx.locale)}</Txt>
              </View>
            ))}
          </View>
        </View>
        <View role="rowgroup">
          {resources.map((rs) => (
            <View role="row" key={rs} style={{ flexDirection: 'row', borderTopWidth: 1, borderColor: th.c('surface.border') }}>
              <View role="rowheader" style={cell}>
                <Txt style={{ fontWeight: '700' }}>{rs}</Txt>
              </View>
              {days.map((d) => (
                <View role="cell" key={d} style={cell}>
                  <Txt>{res.rows.filter((r) => String(getPath(r, ev.resource)) === rs && day(getPath(r, ev.start)) === d).map((r) => `${formatValue(getPath(r, ev.start), 'time', ctx.locale)} ${getPath(r, ev.title)}`).join(', ')}</Txt>
                </View>
              ))}
            </View>
          ))}
        </View>
      </View>
    );
  } else {
    body = (
      <View style={cur === 'week' ? { flexDirection: 'row', flexWrap: 'wrap', gap: 8 } : { gap: 4 }}>
        {days.map((d) => (
          <View key={d} style={cur === 'week' ? { flexGrow: 1, flexBasis: 120, minWidth: 0 } : undefined}>
            <H level={3}>{formatValue(d, 'date', ctx.locale)}</H>
            <View role="list">
              {res.rows
                .filter((r) => day(getPath(r, ev.start)) === d)
                .map((r) => (
                  <View role="listitem" key={r.id} style={{ paddingVertical: 6, paddingHorizontal: 8, marginVertical: 4, borderLeftWidth: 3, borderLeftColor: th.c('brand.primary'), backgroundColor: th.c('surface.base') }}>
                    <Txt>{label(r)}</Txt>
                  </View>
                ))}
            </View>
          </View>
        ))}
      </View>
    );
  }
  return (
    <Card>
      {p.title && <H level={2}>{p.title}</H>}
      <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 8, justifyContent: 'space-between', marginBottom: 8 }}>
        {views.length > 1 && (
          <View role="group" aria-label={ctx.s('calendar.view')} style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 4 }}>
            {views.map((v) => (
              <Btn key={v} label={ctx.s(`calendar.${v}`)} pressed={v === cur} onPress={() => setView(v)} />
            ))}
          </View>
        )}
        {canCreate && <Btn primary label={ctx.s('calendar.new')} onPress={() => ctx.run({ kind: 'command', command: p.create.command, label: '' })} />}
      </View>
      {body}
    </Card>
  );
}

function Notice({ node, ctx }: NodeProps) {
  const th = useT();
  // a countdown changes every minute: read when reached, not said each time (`still`)
  // A toned notice (palette): the status's soft background and its text colour; untoned, the dashed outline.
  const tone = node.props.tone === 'info' || node.props.tone === 'warning' ? node.props.tone : null;
  return (
    <View
      role={node.props.still ? 'note' : 'status'}
      style={
        tone
          ? { borderRadius: th.radius, padding: th.space(4), backgroundColor: th.c(`status.${tone}Soft`) }
          : { borderWidth: 1, borderStyle: 'dashed', borderColor: th.c('surface.border'), borderRadius: th.radius, padding: th.space(4) }
      }
    >
      <Txt style={{ color: tone ? th.c(`status.on${tone === 'info' ? 'Info' : 'Warning'}`) : th.c('text.muted') }}>{node.props.label}</Txt>
      {/* G-PCA-10: the notice's actions, after its text */}
      {(node.actions ?? []).length > 0 && <RowActions>{node.actions.map((a: DocAction, i: number) => <ActionBtn key={i} a={a} ctx={ctx} />)}</RowActions>}
    </View>
  );
}
const TimedNotice = timed(Notice, useMeta);
function Fallback({ ctx }: NodeProps) {
  const th = useT();
  return (
    <View role="status" testID="unknown-block" style={{ borderWidth: 1, borderStyle: 'dashed', borderColor: th.c('surface.border'), borderRadius: th.radius, padding: th.space(4) }}>
      <Txt style={{ color: th.c('text.muted') }}>{ctx.s('notice.unknown_block')}</Txt>
    </View>
  );
}

/** A block with a records-API renderer (native/src/blocks) draws with it when the data door is the records API. */
const byDoor = (blocks: Registry['blocks']): Registry['blocks'] =>
  Object.fromEntries(
    Object.entries(blocks).map(([k, Mock]) => {
      const Rec = RECORDS_BLOCKS[k];
      return [k, Rec ? (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <Rec {...p} /> : <Mock {...p} />) : Mock];
    }),
  );

const ALL_BLOCKS: Registry['blocks'] = byDoor({
  'table@2': Table,
  'table@1': Table,
  'detail@1': Detail,
  'form@2': Form,
  'form@1': Form,
  'tile@1': Tile,
  'calendar@1': Calendar,
  'notice@2': (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <TimedNotice {...p} /> : null),
  'notice@1': Notice,
  'filter-panel@1': NativeFilterPanel,
  'timeframe@1': (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <NativeTimeframe {...p} /> : null),
  'page-header@1': NativePageHeader,
  'widget-card@1': NativeWidgetCard,
  'mode-switch@1': NativeModeSwitch,
  'bulk-bar@1': (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <NativeBulkBar {...p} /> : null),
  'import@1': (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <NativeImport {...p} /> : null),
  'weekly-grid@1': (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <NativeWeeklyGrid {...p} /> : null),
  'chooser@1': NativeChooser,
  'order@1': (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <NativeOrder {...p} /> : null),
  ...Object.fromEntries(Object.entries(RECORDS_ONLY_BLOCKS).map(([k, C]) => [k, (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <C {...p} /> : null)])),
  'media-card@1': (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <NativeMediaCards {...p} /> : null),
  'compare@1': (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <NativeCompare {...p} /> : null),
  'contact-proof@1': (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <NativeContactProof {...p} /> : null),
  'quiz@1': (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <NativeQuiz {...p} /> : null),
  'board@1': (p: NodeProps) => ((p.ctx.api as any).kind === 'records' ? <NativeBoard {...p} /> : null),
  'media@1': NativeMedia,
});

/**
 * The fallback rule for a block that cannot draw what it was sent (a prop value of a shape it does not know): it
 * shows the safety net in its place and the rest of the screen still renders. Never an error screen.
 */
class Safe extends Component<{ C: ComponentType<NodeProps>; props: NodeProps }, { failed: boolean; seen: unknown[] }> {
  state = { failed: false, seen: Safe.inputs(this.props) };
  /** What the block draws from: a new node, document or page data (another record, a refresh) is a fresh try. */
  static inputs(p: { props: NodeProps }): unknown[] {
    return [p.props.node, p.props.ctx.doc, p.props.ctx.data];
  }
  static getDerivedStateFromProps(p: { props: NodeProps }, st: { failed: boolean; seen: unknown[] }) {
    const now = Safe.inputs(p);
    return now.every((x, i) => x === st.seen[i]) ? null : { failed: false, seen: now };
  }
  static getDerivedStateFromError() {
    return { failed: true };
  }
  /** The safety net hides the crash from the window: it is reported here (k-client-diagnostics, rev6 kmob #265). */
  componentDidCatch(e: unknown) {
    reportCrash(e);
  }
  render() {
    const { C, props } = this.props;
    return this.state.failed ? <Fallback {...props} /> : <C {...props} />;
  }
}
const safe = (C: ComponentType<NodeProps>) => (props: NodeProps) => <Safe C={C} props={props} />;

/**
 * A detail section (Phase 1 collapsible): its heading and fields; with `collapsed` set, the heading is a button that
 * folds the section (`aria-expanded`), folded at first when true.
 */
export function Section({ label, collapsed, children }: { label: string; collapsed?: boolean; children: ReactNode }) {
  const th = useT();
  const [shown, setShown] = useState(collapsed !== true);
  if (typeof collapsed !== 'boolean')
    return (
      <View role="region" aria-label={label}>
        <H level={3}>{label}</H>
        {children}
      </View>
    );
  return (
    <View role="region" aria-label={label}>
      <Pressable role="button" aria-expanded={shown} onPress={() => setShown((o) => !o)} style={{ minHeight: th.control, justifyContent: 'center' }}>
        <H level={3}>{`${shown ? '▾' : '▸'} ${label}`}</H>
      </Pressable>
      {shown ? children : null}
    </View>
  );
}
export function nativeRegistry(blocks: string[]): Registry {
  return {
    platform: 'native',
    blocks: Object.fromEntries(blocks.filter((b) => b in ALL_BLOCKS).map((b) => [b, safe(ALL_BLOCKS[b])])),
    primitives: { stack: Stack, grid: Grid, split: Split, tabs: Tabs, region: Region, repeat: Repeat },
    Fallback,
  };
}
export const NATIVE_BLOCKS = Object.keys(ALL_BLOCKS);
export const styles = StyleSheet.create({});
