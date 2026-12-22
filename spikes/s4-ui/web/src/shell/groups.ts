// The sidebar's menu groups, platform-neutral: which groups are open. The web shell (main.tsx) and the native shell
// (native/src/NativeApp.tsx) draw each group as a disclosure button over its items; this decides which are open.
import type { DocNavItem } from '@s4/schema';

export type NavGroup = { id: string; label: string; icon?: string; collapsed?: boolean };

/** The reader's own choices this session, by group id: true open, false closed. */
export type GroupChoices = Readonly<Record<string, boolean>>;

/** The group holding the current page, if any. */
export function currentGroup(items: readonly DocNavItem[], current: string): string | undefined {
  return items.find((i) => i.group && i.route === current)?.group;
}

/**
 * Is the group open? The reader's own choice wins; without one, the group holding the current page is open, and a
 * group the navigation marks `collapsed` starts closed. Every other group is open.
 */
export function groupOpen(g: NavGroup, items: readonly DocNavItem[], current: string, choices: GroupChoices): boolean {
  if (Object.hasOwn(choices, g.id)) return choices[g.id];
  if (currentGroup(items, current) === g.id) return true;
  return !g.collapsed;
}

/** The choices after the reader pressed the group's button. */
export function toggleGroup(choices: GroupChoices, g: NavGroup, items: readonly DocNavItem[], current: string): GroupChoices {
  return { ...choices, [g.id]: !groupOpen(g, items, current, choices) };
}

/**
 * The choices after the page changed: the group holding the new page opens (its earlier choice is forgotten), so the
 * current page is never hidden in a closed group. Other choices stay.
 */
export function onPage(choices: GroupChoices, items: readonly DocNavItem[], current: string): GroupChoices {
  const g = currentGroup(items, current);
  if (!g || !Object.hasOwn(choices, g)) return choices;
  const { [g]: _, ...rest } = choices;
  return rest;
}
