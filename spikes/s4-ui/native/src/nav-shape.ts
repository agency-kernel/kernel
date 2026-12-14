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

/** The side panel's shadow (sidebar and rail), left out while it draws nothing (today's look). */
export function sidebarShadow(t: Record<string, string>): { boxShadow?: string } {
  const v = t['nav.sidebar.shadow'];
  return clear(v) ? {} : { boxShadow: v };
}
