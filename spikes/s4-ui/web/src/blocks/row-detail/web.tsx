// G-UIK-2: a list row's details, opened in place under the row (an alternative to the drawer): key-value cards, each
// with an icon tile, its title and its own column count. Only fields the list already returned are shown: the row
// detail reads nothing more, so it can show nothing the list could not. Tokens only (styles.css).
import type { ReactNode } from 'react';
import { Icon } from '../../icons.tsx';
import './styles.css';

export type RowDetailSection = { label?: string; icon?: string; columns?: number; fields: string[] };

/** The toggle in a row's first cell: names the row's details, says whether they are open, points at them. */
export function RowDetailToggle({ expanded, controls, label, onToggle }: { expanded: boolean; controls: string; label: string; onToggle: () => void }) {
  return (
    <button type="button" className="btn icon-btn row-detail-toggle" aria-expanded={expanded} aria-controls={expanded ? controls : undefined} aria-label={label} onClick={onToggle}>
      <Icon name={expanded ? 'chevron-down' : 'chevron-right'} />
    </button>
  );
}

/** The opened details: one card per section, each field's label and its value as the list draws it. */
export function RowDetail({ id, sections, fieldLabel, value }: { id: string; sections: RowDetailSection[]; fieldLabel: (f: string) => string; value: (f: string) => ReactNode }) {
  return (
    <div id={id} className="row-detail" role="region" aria-label={sections.map((s) => s.label).filter(Boolean).join(', ') || undefined}>
      {sections.map((s, i) => (
        <section key={i} className="row-detail-card" aria-label={s.label}>
          {(s.label || s.icon) && (
            <header className="row-detail-head">
              {s.icon && (
                <span className="row-detail-icon" aria-hidden="true">
                  <Icon name={s.icon} />
                </span>
              )}
              {s.label && <h3 className="row-detail-title">{s.label}</h3>}
            </header>
          )}
          <dl className="row-detail-fields" style={{ gridTemplateColumns: `repeat(${Math.min(Math.max(s.columns ?? 1, 1), 4)}, minmax(0, 1fr))` }}>
            {s.fields.map((f) => (
              <div key={f} className="row-detail-field">
                <dt>{fieldLabel(f)}</dt>
                <dd>{value(f)}</dd>
              </div>
            ))}
          </dl>
        </section>
      ))}
    </div>
  );
}
