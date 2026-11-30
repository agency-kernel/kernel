// The web icon: a registry name drawn as inline SVG in the surrounding text colour. An unknown name draws nothing
// (the fallback rule): never an error, never a placeholder that would read as meaning.
import { createElement } from 'react';
import { iconShape } from '@s4/runtime';

export function Icon({ name, size, label }: { name: string | undefined; size?: number; label?: string }) {
  const shape = typeof name === 'string' ? iconShape(name) : null;
  if (!shape) return null;
  return (
    <svg
      className="icon"
      data-icon={name}
      viewBox="0 0 24 24"
      width={size ?? '1em'}
      height={size ?? '1em'}
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      role={label ? 'img' : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      focusable="false"
    >
      {shape.map(([tag, attrs], i) => createElement(tag, { key: i, ...attrs }))}
    </svg>
  );
}
