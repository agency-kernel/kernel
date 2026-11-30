// The segmented widget on the web: a radio group of buttons (one tab stop, arrows move and choose, as a native radio
// group does). The caller falls back to its select when `segmentedFits` is false.
import { useRef } from 'react';
import { choose, moveTo, type SegOption } from './logic.ts';
import './styles.css';

export function Segmented({ id, label, labelledBy, describedBy, options, value, nullable, disabled, invalid, onChange }: { id: string; label?: string; labelledBy?: string; describedBy?: string; options: SegOption[]; value: unknown; nullable?: boolean; disabled?: boolean; invalid?: boolean; onChange: (v: string | null) => void }) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const cur = options.findIndex((o) => o.value === value);
  return (
    <div id={id} role="radiogroup" aria-label={label} aria-labelledby={labelledBy} aria-describedby={describedBy} aria-invalid={invalid || undefined} aria-disabled={disabled || undefined} className="segmented" data-widget="segmented">
      {options.map((o, i) => (
        <button
          key={o.value}
          ref={(el) => {
            refs.current[i] = el;
          }}
          type="button"
          role="radio"
          aria-checked={i === cur}
          tabIndex={i === (cur < 0 ? 0 : cur) ? 0 : -1}
          disabled={disabled}
          data-value={o.value}
          onClick={() => onChange(choose(value, o.value, !!nullable))}
          onKeyDown={(e) => {
            const j = moveTo(i, e.key, options.length);
            if (j === null) return;
            e.preventDefault();
            refs.current[j]?.focus();
            onChange(options[j].value);
          }}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}
