// Button shape from the button tokens (G-THEME-23), shared by the native Btn and the shell header's quick actions.
// Pure (no React Native import), so the unit tests read it.

const px = (v: string | undefined, d: number) => (v ? parseFloat(v) : d);

/** A colour value with nothing to draw (`transparent`, or an alpha of 0): a shadow in it is left out. */
export const clear = (v: string | undefined) => !v || /transparent\s*$|\/\s*0\s*\)\s*$/.test(v.trim());

/**
 * A button's shape from the button tokens (G-THEME-23): its kind's radius and label weight, the shared horizontal
 * padding, and the primary shadow (left out while it draws nothing, today's look). `kind` is the button's look:
 * a pressed segment or a selected tab draws as primary.
 */
export function buttonShape(t: Record<string, string>, kind: 'default' | 'primary') {
  const k = kind === 'default' ? 'button' : `button.${kind}`;
  const shadow = kind === 'primary' ? t['button.primary.shadow'] : undefined;
  return {
    box: { borderRadius: px(t[`${k}.radius`], 8), paddingHorizontal: px(t['button.paddingX'], 14), ...(clear(shadow) ? {} : { boxShadow: shadow }) },
    label: { fontWeight: (t[`${k}.weight`] ?? '400') as any },
  };
}

/** The sheet the page sits on (ds-foundations): its fill, and the frame around it when the theme gives one. */
export function sheetShape(t: Record<string, string>) {
  const margin = px(t['sheet.margin'], 0);
  return { backgroundColor: t['sheet.background'], borderRadius: px(t['sheet.radius'], 0), marginVertical: margin, marginEnd: margin };
}
