// G-UIK-1: a form group drawn as a section card (icon tile, overline, description), and a drawer region drawn as an
// inline panel where the page lays it out (title, subtitle, close link, accent rule). Tokens only (styles.css).
import { useEffect, useId, useRef, type ReactNode } from 'react';
import { Icon } from '../../icons.tsx';
import { isCard } from './logic.ts';
import './styles.css';

type Group = { group?: string; variant?: string; icon?: string; description?: string };

/** One group of a records form: a plain group (heading only) or a section card; `children` is its field grid. */
export function FormSection({ g, children }: { g: Group; children: ReactNode }) {
  const id = useId();
  if (!isCard(g))
    return (
      <div role="group" aria-label={g.group ?? undefined} className="form-group">
        {g.group && <h3>{g.group}</h3>}
        {children}
      </div>
    );
  return (
    <section role="group" aria-label={g.group ?? undefined} aria-describedby={g.description ? `${id}-d` : undefined} className="form-group form-section" data-variant="card">
      {(g.group || g.icon || g.description) && (
        <header className="form-section-head">
          {g.icon && (
            <span className="form-section-icon" aria-hidden="true">
              <Icon name={g.icon} />
            </span>
          )}
          <span className="form-section-text">
            {g.group && <h3 className="form-section-title">{g.group}</h3>}
            {g.description && (
              <p id={`${id}-d`} className="form-section-desc">
                {g.description}
              </p>
            )}
          </span>
        </header>
      )}
      {children}
    </section>
  );
}

/** A drawer region with `presentation: inline`: a panel in the page's flow, focused when it opens. */
export function InlinePanel({ label, subtitle, dismiss, body }: { label: string; subtitle?: string; dismiss: { href: string; label: string }; body: ReactNode }) {
  const id = useId();
  const head = useRef<HTMLHeadingElement>(null);
  useEffect(() => head.current?.focus(), []);
  return (
    <section aria-labelledby={`${id}-t`} className="inline-panel" data-presentation="inline">
      <header className="inline-panel-head">
        <span className="inline-panel-text">
          <h2 id={`${id}-t`} ref={head} tabIndex={-1} className="inline-panel-title">
            {label}
          </h2>
          {subtitle && <p className="inline-panel-subtitle">{subtitle}</p>}
        </span>
        <a className="btn inline-panel-close" href={dismiss.href}>
          <Icon name="x" />
          <span>{dismiss.label}</span>
        </a>
      </header>
      {body}
    </section>
  );
}
