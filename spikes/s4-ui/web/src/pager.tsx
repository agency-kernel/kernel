// The numbered pager of a records list (G-PCC-PW5): "Showing x–y of n", the rows per page (ds-paging-web), Previous, the
// page numbers with gaps, Next and, when some pages have no button, a "Go to" page entry. The page buttons come from
// the runtime (`pageItems`), shared with native. Previous and Next stay in the tab order at the first and last page
// (`aria-disabled`): a disabled button would drop the keyboard's focus as the reader arrives there.
import { useId, useState } from 'react';
import { goToPage, interpolate, pageCount, pageItems } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { Icon } from './icons.tsx';

type Props = { ctx: RenderCtx; page: number; size: number; sizes: number[]; shown: number; total: number; setPage: (p: number) => void; setSize: (n: number) => void };
export function NumberedPager({ ctx, page, size, sizes, shown, total, setPage, setSize }: Props) {
  const sizeId = useId();
  const pages = pageCount(total, size);
  const [entry, setEntry] = useState('');
  const go = () => {
    const to = goToPage(entry, pages);
    if (to !== null) setPage(to);
    setEntry('');
  };
  const items = pageItems(page, pages);
  const to = (n: number) => ({ 'aria-disabled': n < 0 || n >= pages, onClick: () => n >= 0 && n < pages && setPage(n) });
  const range = { from: String(total ? page * size + 1 : 0), to: String(Math.min(total, page * size + shown)), total: String(total) };
  return (
    <footer className="pager numbered">
      {/* an empty list says so itself: its count is for screen readers, which hear a search that finds nothing */}
      <p className={total ? 'meta' : 'visually-hidden'} role="status" data-total={total}>
        {interpolate(ctx.s('table.showing', 'Showing {from}–{to} of {total}'), range)}
      </p>
      {sizes.length > 1 && total > sizes[0] && (
        <span className="rows-per-page">
          <label htmlFor={sizeId}>{ctx.s('table.rows_per_page', 'Rows per page')}</label>
          <select id={sizeId} value={size} onChange={(e) => setSize(Number(e.target.value))}>
            {sizes.map((n) => (
              <option key={n} value={n}>
                {n}
              </option>
            ))}
          </select>
        </span>
      )}
      {pages > 1 && (
        <nav aria-label={ctx.s('table.pages', 'Pages')}>
          <button type="button" className="btn icon-btn" aria-label={ctx.s('table.prev', 'Previous')} {...to(page - 1)}>
            <Icon name="chevron-left" />
          </button>
          {items.map((it, i) =>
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
          <button type="button" className="btn icon-btn" aria-label={ctx.s('table.next', 'Next')} {...to(page + 1)}>
            <Icon name="chevron-right" />
          </button>
          {items.includes('gap') && (
            <label className="go-to">
              {ctx.s('table.go_to', 'Go to page')}
              <input type="number" inputMode="numeric" min={1} max={pages} value={entry} onChange={(e) => setEntry(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && go()} />
            </label>
          )}
        </nav>
      )}
    </footer>
  );
}
