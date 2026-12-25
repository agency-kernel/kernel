// The help text of a form field (`help`, G-PCW-9): one sentence the page writes under the field, in the reader's
// language, read out with the field (`aria-describedby`; `accessibilityHint` on a device). Shared by web and native.

/** The field's help, when the page gives one. */
export const fieldHelp = (f: unknown): string | undefined => (typeof f === 'object' && f !== null ? (f as { help?: string }).help : undefined) || undefined;

/** What describes the control `id`: its help, the hint of a choice list, its error, in the order they are drawn. */
export function describedIds(id: string, on: { help?: unknown; hint?: unknown; err?: unknown }): string | undefined {
  return (['help', 'hint', 'err'] as const).filter((k) => on[k]).map((k) => `${id}-${k}`).join(' ') || undefined;
}
