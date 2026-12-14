// Tab shape and colours from the tab tokens (G-THEME-27), for the native tab strip. Pure (no React Native import), so
// the unit tests read it.

const px = (v: string | undefined, d: number) => (v ? parseFloat(v) : d);
/** The selected tab's token group (the theme's `tab.active.*`). */
const SEL = 'tab.active';

/** The strip's rule colour, and a tab's padding, indicator and label for its state (`active`: the selected tab). */
export function tabShape(t: Record<string, string>, active: boolean) {
  return {
    strip: { borderColor: t['tab.strip.border'] ?? t['color.surface.border'] },
    box: {
      paddingHorizontal: px(t['tab.paddingX'], 16),
      borderBottomWidth: px(t[`${SEL}.indicatorWidth`], 3),
      borderColor: active ? (t[`${SEL}.indicator`] ?? t['color.brand.primary']) : 'transparent',
    },
    label: {
      color: active ? (t[`${SEL}.text`] ?? t['color.text.default']) : (t['tab.text'] ?? t['color.text.muted']),
      fontWeight: (active ? (t[`${SEL}.weight`] ?? '600') : (t['tab.weight'] ?? '400')) as any,
    },
  };
}
