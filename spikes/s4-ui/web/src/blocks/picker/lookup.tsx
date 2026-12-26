// A text field with suggestions from an outside lookup (ADR 035 decision 9). It is a text field first: what is typed is
// the value at once, and a suggestion only replaces it.
import { useState } from 'react';
import { interpolate, type FieldMeta } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { useSuggestions } from './hooks.ts';
import { sourceOf, suggested } from './logic.ts';

export function LookupInput({ m, n, value, set, id, err, hint, ctx }: { m: FieldMeta; n: string; value: unknown; set: (v: string, filled?: Record<string, unknown>) => void; id: string; err?: string; hint?: boolean; ctx: RenderCtx }) {
  const [asking, setAsking] = useState(false);
  const source = sourceOf(m)!;
  const text = typeof value === 'string' ? value : '';
  const items = useSuggestions(ctx, source.connector, text, asking);
  const list = `${id}-options`;
  return (
    <div
      className="ref-picker"
      data-connector={source.connector}
      onKeyDown={(e) => e.key === 'Escape' && setAsking(false)}
      onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && setAsking(false)}
    >
      <input
        id={id}
        role="combobox"
        type="text"
        autoComplete="off"
        aria-expanded={items.length > 0}
        aria-controls={list}
        aria-autocomplete="list"
        aria-invalid={err ? true : undefined}
        aria-describedby={[hint && `${id}-hint`, err && `${id}-err`].filter(Boolean).join(' ') || undefined}
        aria-required={m.required || undefined}
        value={text}
        onChange={(e) => (setAsking(true), set(e.target.value))}
      />
      {items.length > 0 && (
        <ul id={list} role="listbox" className="ref-options" aria-label={interpolate(ctx.s('picker.suggestions', 'Suggestions: {label}'), { label: m.label })}>
          {items.map((x) => (
            <li key={x.label} role="option" aria-selected={false}>
              <button
                type="button"
                onMouseDown={(e) => e.preventDefault() /* keeps the input's focus: leaving it closes the list before the click */}
                onClick={() => {
                  const to = suggested(source, n, x);
                  setAsking(false);
                  set(to.text, to.rest);
                }}
              >
                {x.label}
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
