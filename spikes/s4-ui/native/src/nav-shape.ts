// Menu item and side panel shape from the navigation tokens (G-THEME-25). Pure (no React Native import), so the unit
// tests read it.
import { clear } from './button-shape.ts';

const px = (v: string | undefined, d: number) => (v ? parseFloat(v) : d);

/**
 * A menu item's padding, radius and label weight. A rail or bottom-tab item (`vertical`) keeps its narrow 2 pt sides
 * and reads only the vertical padding.
 */
export function navItemShape(t: Record<string, string>, selected: boolean, vertical: boolean) {
  return {
    box: { paddingVertical: px(t['nav.item.paddingY'], 6), paddingHorizontal: vertical ? 2 : px(t['nav.item.paddingX'], 10), borderRadius: px(t['nav.item.radius'], 8) },
    label: { fontWeight: (t[selected ? 'nav.item.current.weight' : 'nav.item.weight'] ?? (selected ? '600' : '400')) as any },
  };
}

/** The side panel's shadow (sidebar and rail), over the page's sheet; left out while it draws nothing (today's look). */
export function sidebarShadow(t: Record<string, string>): { boxShadow?: string; zIndex?: number } {
  const v = t['nav.sidebar.shadow'];
  return clear(v) ? {} : { boxShadow: v, zIndex: 1 };
}

/** The mark behind the icon of a phone's current tab, left out while it draws nothing (today's look). */
export function tabMark(t: Record<string, string>) {
  return clear(t['nav.tab.mark']) ? undefined : { backgroundColor: t['nav.tab.mark'], borderRadius: px(t['nav.item.radius'], 8), paddingHorizontal: px(t['space.3'], 12) };
}

/** The shell's controls at the foot of the side menu (`layout.controls: side`): in a row, or one under the other in a rail. */
export function controlsShape(t: Record<string, string>, rail: boolean) {
  const room = px(t['space.2'], 8);
  return { paddingTop: room, gap: room, flexDirection: rail ? ('column' as const) : ('row' as const), flexWrap: 'wrap' as const, alignItems: 'center' as const };
}

const TRANSFORMS = ['uppercase', 'none', 'capitalize', 'lowercase'] as const;

/**
 * A menu group label's look (G-PCL-8): its case from `nav.group.transform` (uppercase, as before), and its text, fill
 * and outline from `nav.group.*`, or `nav.group.expanded.*` while the group is expanded (by default the closed values).
 */
export function groupLook(t: Record<string, string>, expanded: boolean) {
  const k = (name: string) => (expanded ? t[`nav.group.expanded.${name}`] : undefined) ?? t[`nav.group.${name}`];
  const tr = t['nav.group.transform'];
  return {
    transform: (TRANSFORMS as readonly string[]).includes(tr) ? (tr as (typeof TRANSFORMS)[number]) : ('uppercase' as const),
    text: k('text') ?? t['color.text.muted'],
    background: k('background') ?? 'transparent',
    border: k('border') ?? 'transparent',
    /** no outline while it draws nothing (today's look: no extra width) */
    borderWidth: clear(k('border')) ? 0 : 1,
    radius: px(t['nav.group.radius'], 8),
    padX: px(t['nav.group.padding'], 0),
  };
}
