import { pageItems } from '@s4/runtime';
import type { ST } from './i18n';

/** Rows shown at a time: one read of the server (`readPage`). */
export const PAGE_ROWS = 25;

/** What is shown of a longer list, and its pages by number; nothing for a list that fits on one. */
export function Pager({ t, name, page, total, go }: { t: ST; name: string; page: number; total: number; go: (page: number) => void }) {
  const pages = Math.ceil(total / PAGE_ROWS);
  if (pages < 2) return null;
  // a step past an end does nothing, and keeps the keyboard where it is (a disabled button would lose it)
  const step = (to: number) => ({ 'aria-disabled': to < 0 || to >= pages, onClick: () => to >= 0 && to < pages && go(to) });
  return (
    <div className="pages">
      <span className="muted small" role="status">
        {t('pages.range', { from: page * PAGE_ROWS + 1, to: Math.min(total, (page + 1) * PAGE_ROWS), total })}
      </span>
      <nav aria-label={t('pages.of', { name })}>
        <button type="button" className="icon" aria-label={t('pages.previous')} {...step(page - 1)}>
          ‹
        </button>
        {pageItems(page, pages).map((n, i) =>
          n === 'gap' ? (
            <span key={`gap-${i}`} aria-hidden="true">
              …
            </span>
          ) : (
            <button key={n} type="button" className="icon" aria-label={t('pages.page', { n: n + 1 })} aria-current={n === page ? 'page' : undefined} onClick={() => go(n)}>
              {n + 1}
            </button>
          ),
        )}
        <button type="button" className="icon" aria-label={t('pages.next')} {...step(page + 1)}>
          ›
        </button>
      </nav>
    </div>
  );
}
