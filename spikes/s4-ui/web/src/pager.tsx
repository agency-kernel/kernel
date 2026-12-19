// The numbered pager of a records list (G-PCC-PW5): "Showing x–y of n", Previous, the page numbers with gaps, Next and
// a "Go to" page entry. The page buttons come from the runtime (`pageItems`), shared with native.
import { useState } from 'react';
import { goToPage, interpolate, pageCount, pageItems } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { Icon } from './icons.tsx';

export function NumberedPager({ ctx, page, size, shown, total, setPage }: { ctx: RenderCtx; page: number; size: number; shown: number; total: number; setPage: (p: number) => void }) {
  const pages = pageCount(total, size);
  const [entry, setEntry] = useState('');
  const go = () => {
    const to = goToPage(entry, pages);
    if (to !== null) setPage(to);
    setEntry('');
  };
  const range = { from: String(total ? page * size + 1 : 0), to: String(Math.min(total, page * size + shown)), total: String(total) };
  return (
    <footer className="pager numbered">
      <p className="meta" role="status" data-total={total}>
        {interpolate(ctx.s('table.showing', 'Showing {from}–{to} of {total}'), range)}
      </p>
      {pages > 1 && (
        <nav aria-label={ctx.s('table.pages', 'Pages')}>
          <button type="button" className="btn icon-btn" aria-label={ctx.s('table.prev', 'Previous')} disabled={page === 0} onClick={() => setPage(page - 1)}>
            <Icon name="chevron-left" />
          </button>
          {pageItems(page, pages).map((it, i) =>
            it === 'gap' ? (
              <span key={`gap-${i}`} className="gap" aria-hidden="true">
                …
              </span>
            ) : (
              <button key={it} type="button" className="btn page" aria-label={interpolate(ctx.s('table.page', 'Page {n}'), { n: String(it + 1) })} aria-current={it === page ? 'page' : undefined} onClick={() => setPage(it)}>
                {it + 1}
              </button>
            ),
          )}
          <button type="button" className="btn icon-btn" aria-label={ctx.s('table.next', 'Next')} disabled={page + 1 >= pages} onClick={() => setPage(page + 1)}>
            <Icon name="chevron-right" />
          </button>
          <label className="go-to">
            {ctx.s('table.go_to', 'Go to page')}
            <input type="number" inputMode="numeric" min={1} max={pages} value={entry} onChange={(e) => setEntry(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && go()} onBlur={() => entry && go()} />
          </label>
        </nav>
      )}
    </footer>
  );
}
