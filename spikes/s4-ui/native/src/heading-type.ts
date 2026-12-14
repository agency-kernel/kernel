// Heading type from the heading tokens (G-THEME-24), shared by the page title and the section headings (`H`).
// Pure (no React Native import), so the unit tests read it.

/** A letter spacing as React Native takes it: points, from an `em` (a ratio of the font size) or a `px` length. */
function spacing(v: string | undefined, size: number): number {
  const n = parseFloat(v ?? '');
  if (!Number.isFinite(n)) return 0;
  return v!.trim().endsWith('em') ? Math.round(n * size * 100) / 100 : n;
}

/** The weight and letter spacing of a page title (`title`) or a section heading (`section`) of `size` points. */
export function headingType(t: Record<string, string>, kind: 'title' | 'section', size: number) {
  return { fontWeight: (t[`heading.${kind}.weight`] ?? (kind === 'title' ? '700' : '600')) as any, letterSpacing: spacing(t[`heading.${kind}.tracking`], size) };
}
