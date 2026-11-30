// A detail section (Phase 1 collapsible): its heading and fields; with `collapsed` set, the section folds behind its
// heading (a native <details>: keyboard and screen readers get the disclosure for free), folded at first when true.
import type { ReactNode } from 'react';

export function DetailSection({ label, collapsed, children }: { label: string; collapsed?: boolean; children: ReactNode }) {
  if (typeof collapsed !== 'boolean')
    return (
      <section aria-label={label} className="detail-section">
        <h3>{label}</h3>
        {children}
      </section>
    );
  return (
    <section aria-label={label} className="detail-section">
      <details className="collapsible" open={!collapsed}>
        <summary>
          <h3>{label}</h3>
        </summary>
        {children}
      </details>
    </section>
  );
}
