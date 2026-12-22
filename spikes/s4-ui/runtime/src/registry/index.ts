// The UI registries' names (docs: UI conception 5.4, closed vocabularies): the icons, tones and formats a pack may
// name. The compiler refuses a name outside these lists; a renderer that meets one anyway (an older client, a
// hand-edited document) renders plain text or nothing, never an error. Adding a name is a kernel change (tier 2)
// with a catalogue example. The renderers, SVG paths and tone tokens behind each name live beside this file.

export { ICON_NAMES, TONE_NAMES, FORMAT_NAMES, type IconName, type ToneName, type FormatName, type RegistryKind } from './names.ts';
export { ICON_SHAPES, iconFor, iconShape, type IconNode } from './icons.ts';
export { DEFAULT_ICON_SET, ICON_SET_KEY, ICON_SET_NAMES, ICON_SETS, iconSetOf, resolveIcon, type IconSet, type SetNode } from './icon-sets.ts';
export { TONE_TOKENS, toneOf, toneFor, toneCssVar, toneValue } from './tones.ts';
export { avatarOf, counterOf, counterTone, elapsedOf, FORMATS, formatHref, formatOf, labelsOf, pillTone, stepsOf, type FormatEntry, type FormatOptions, type FormatRender, type Step, type StepConfig } from './formats.ts';

import { FORMAT_NAMES, ICON_NAMES, TONE_NAMES, type RegistryKind } from './names.ts';

const KNOWN: Record<RegistryKind, ReadonlySet<string>> = {
  icon: new Set(ICON_NAMES),
  tone: new Set(TONE_NAMES),
  format: new Set(FORMAT_NAMES),
};

/** Whether `name` is in the `kind` registry. An unknown kind is never known. */
export function isKnown(kind: RegistryKind, name: string): boolean {
  return Object.hasOwn(KNOWN, kind) && KNOWN[kind].has(name);
}
