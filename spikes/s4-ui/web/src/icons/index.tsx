// The web icon: a registry name drawn as inline SVG in the surrounding text colour, in the icon set the tenant theme
// names (`icons.set`, provided once at the app root). An unknown name draws nothing (the fallback rule): never an
// error, never a placeholder that would read as meaning; a name the set lacks draws from the default set.
import { createContext, createElement, useContext, type ReactNode } from 'react';
import { resolveIcon } from '@s4/runtime';

const IconSetContext = createContext<string | undefined>(undefined);

/** Every `<Icon>` below draws from `set` (a theme's `icons.set`; unknown or absent: the default set). */
export function IconSetProvider({ set, children }: { set: string | undefined; children: ReactNode }) {
  return <IconSetContext.Provider value={set}>{children}</IconSetContext.Provider>;
}

export function Icon({ name, size, label }: { name: string | undefined; size?: number; label?: string }) {
  const r = resolveIcon(name, useContext(IconSetContext));
  if (!r) return null;
  return (
    <svg
      className="icon"
      data-icon={name}
      data-icon-set={r.set === 'default' ? undefined : r.set}
      viewBox={r.def.viewBox}
      width={size ?? '1em'}
      height={size ?? '1em'}
      {...r.def.root}
      role={label ? 'img' : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      focusable="false"
    >
      {r.shape.map(([tag, attrs], i) => createElement(tag, { key: i, ...attrs }))}
    </svg>
  );
}

export { DEFAULT_ICON_SET, ICON_SET_KEY, ICON_SET_NAMES, ICON_SETS, iconSetOf, resolveIcon } from '@s4/runtime';
