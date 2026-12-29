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

/**
 * What a control draws over its own fill (ds-components): the theme's pressed or hover colour, nothing on one that
 * cannot be used or while the theme gives none (today's look).
 */
export function stateFill(t: Record<string, string>, on: { pressed?: boolean; hovered?: boolean; disabled?: boolean }): string | undefined {
  const v = on.disabled ? undefined : on.pressed ? t['state.pressed'] : on.hovered ? t['state.hover'] : undefined;
  return clear(v) ? undefined : v;
}

/** One of a few, side by side: the track they sit in, and an option's fill and label (`on`: the one chosen). */
export function choiceShape(t: Record<string, string>, on: boolean) {
  const shadow = t['choice.current.shadow'];
  return {
    track: { borderWidth: px(t['border.width.thin'], 1), borderColor: t['choice.border'], borderRadius: px(t['choice.radius'], 8), backgroundColor: t['choice.background'], padding: px(t['choice.padding'], 0) },
    box: { borderRadius: px(t['choice.item.radius'], 0), backgroundColor: on ? t['choice.current.background'] : 'transparent', ...(on && !clear(shadow) ? { boxShadow: shadow } : {}) },
    label: { color: on ? t['choice.current.text'] : t['choice.text'] },
  };
}

const TONED = ['success', 'warning', 'danger', 'info'];
/** A pill's box while the theme fills pills in their tone; null while it does not (today's look: coloured text). */
export function pillBox(t: Record<string, string>, tone: string) {
  if (TONED.every((k) => t[`pill.${k}`] === t['pill.background'])) return null;
  const border = t['pill.border'];
  return {
    alignSelf: 'flex-start' as const,
    borderRadius: px(t['pill.radius'], 999),
    backgroundColor: TONED.includes(tone) ? t[`pill.${tone}`] : t['pill.background'],
    paddingHorizontal: px(t['space.2'], 8),
    paddingVertical: px(t['space.1'], 4) / 2,
    ...(clear(border) ? {} : { borderWidth: px(t['border.width.thin'], 1), borderColor: border }),
  };
}

/** A phone's dialog has never had sharper corners than these. */
const DIALOG_CORNER = 12;
/** A dialog's corners and room. */
export const dialogShape = (t: Record<string, string>) => ({ borderRadius: Math.max(DIALOG_CORNER, px(t['dialog.radius'], DIALOG_CORNER)), padding: px(t['dialog.padding'], 16) });
