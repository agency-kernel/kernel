// G-RESP-3: filters on a phone or a tablet. A button carrying the active count opens a bottom sheet over a scrim; the
// widgets inside change a draft, and closing the sheet (Apply, the close button, Escape or the scrim) applies it.
// Focus stays in the sheet while it shows and goes back to the button after (G-RESP-4's useModal).
import { useEffect, useId, useRef, useState, type ComponentType, type ReactNode } from 'react';
import { countText, stateKey } from '@s4/runtime';
import type { NodeProps } from '@s4/runtime/host';
import { Icon } from '../../icons.tsx';
import { useModal } from '../overlay/web.tsx';
import { asSheet, filterTerms, type Presentation } from './logic.ts';
import './styles.css';

/** The viewport width, kept current (infinite where there is no window: a server render takes the inline panel). */
function useViewportWidth(): number {
  const [w, setW] = useState(() => (typeof window === 'undefined' ? Infinity : window.innerWidth));
  useEffect(() => {
    const on = () => setW(window.innerWidth);
    window.addEventListener('resize', on);
    return () => window.removeEventListener('resize', on);
  }, []);
  return w;
}

/** Whether the panel shows as a sheet now. */
export function useSheet(presentation: Presentation | undefined): boolean {
  return asSheet(presentation, useViewportWidth());
}

type Labels = { apply: string; reset: string; dismiss: string };

/** The sheet itself, mounted while it shows: modal, its header with the title and a close button, then the widgets,
 *  then Reset and Apply. */
function SheetPanel({ id, title, labels, finish, reset, canReset, children }: { id: string; title: string; labels: Labels; finish: () => void; reset: () => void; canReset: boolean; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useModal(ref, finish);
  return (
    <>
      <div className="overlay-scrim" data-scrim aria-hidden="true" onClick={finish} />
      <div ref={ref} id={id} role="dialog" aria-modal="true" aria-labelledby={`${id}-title`} className="fp-sheet" tabIndex={-1}>
        <div className="fp-sheet-head">
          <h2 id={`${id}-title`}>{title}</h2>
          <button type="button" className="btn fp-sheet-x" aria-label={labels.dismiss} onClick={finish}>
            <span aria-hidden="true">×</span>
          </button>
        </div>
        <div className="fp-sheet-body">{children}</div>
        <div className="fp-sheet-foot">
          {/* never disabled: a focused button that turns disabled drops focus out of the sheet, and Escape with it */}
          <button type="button" className="btn" onClick={reset} aria-disabled={canReset ? undefined : true}>
            {labels.reset}
          </button>
          <button type="button" className="btn primary" onClick={finish}>
            {labels.apply}
          </button>
        </div>
      </div>
    </>
  );
}

/**
 * A filter panel as a button and a bottom sheet. `count` is the active-filter text on the button (empty: none);
 * `apply` runs when the sheet closes, `reset` empties the draft (applied on close too).
 */
export function FilterSheet({ node, title, count, labels, apply, reset, canReset, filter, children }: { node: string; title: string; count: string; labels: Labels; apply: () => void; reset: () => void; canReset: boolean; filter?: string; children: ReactNode }) {
  const [shown, setShown] = useState(false);
  const id = `${node}-sheet-${useId().replace(/[^a-zA-Z0-9]/g, '')}`;
  const finish = () => {
    setShown(false);
    apply();
  };
  return (
    <section className="block filter-panel fp-as-sheet" data-node={node} data-filter={filter} data-sheet aria-label={title}>
      <button type="button" className="btn fp-sheet-button" aria-haspopup="dialog" aria-expanded={shown} aria-controls={shown ? id : undefined} onClick={() => setShown(true)}>
        <Icon name="filter" />
        {title}
        {count && <span className="badge">{count}</span>}
      </button>
      {shown && (
        <SheetPanel id={id} title={title} labels={labels} finish={finish} reset={reset} canReset={canReset}>
          {children}
        </SheetPanel>
      )}
    </section>
  );
}

/**
 * A filter bar below 768 px starts folded behind its title and the count of terms in use, so a config list does not
 * open on a bar 100-400 px high; from 768 px up it is drawn as it is.
 */
export function foldOnPhone(Bar: ComponentType<NodeProps>): (props: NodeProps) => ReactNode {
  return function FoldedBar(props: NodeProps) {
    const narrow = useSheet('auto');
    if (!narrow) return <Bar {...props} />;
    const { node, ctx } = props;
    const n = filterTerms(ctx.state?.[stateKey.filter(node.props.targets?.[0])]);
    const title: string = node.props.title ?? ctx.s('filter.title', 'Filters');
    return (
      <details className="fp-fold" data-fold={node.id}>
        <summary>
          <span aria-hidden="true" className="fp-chevron" />
          {title}
          {n > 0 && <span className="badge">{countText(ctx, 'filter.panel.count', n, '{n} set')}</span>}
        </summary>
        <Bar {...props} />
      </details>
    );
  };
}
