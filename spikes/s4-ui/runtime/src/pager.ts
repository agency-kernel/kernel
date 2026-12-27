// A list's footer and toolbar helpers (G-PCC-PW5): which page buttons a list shows, the page a "Go to" entry names,
// and how many filters are set. Pages are 0-based here; the reader sees them 1-based. Shared by the web and native
// records tables.

/** A page number, or a gap where pages are left out. */
export type PageItem = number | 'gap';

/** The page buttons of a numbered pager: every page when there are few (at most `2 * around + 5`); else the first and
 *  last page, the current one and `around` pages on each side, with a gap where two or more pages are left out (a single
 *  page left out is shown instead of a gap). */
export function pageItems(page: number, pages: number, around = 1): PageItem[] {
  if (!(pages > 0)) return [];
  if (pages <= 2 * around + 5) return Array.from({ length: pages }, (_, i) => i);
  const keep = new Set<number>([0, pages - 1]);
  for (let i = page - around; i <= page + around; i++) if (i >= 0 && i < pages) keep.add(i);
  const out: PageItem[] = [];
  let prev = -1;
  for (const n of [...keep].sort((a, b) => a - b)) {
    if (n - prev === 2) out.push(n - 1);
    else if (n - prev > 2) out.push('gap');
    out.push(n);
    prev = n;
  }
  return out;
}

/** The page a "Go to" entry names (the reader's 1-based number), held to the list's pages; null when it names none. */
export function goToPage(text: string, pages: number): number | null {
  const n = Number(text.trim());
  if (text.trim() === '' || !Number.isInteger(n) || !(pages > 0)) return null;
  return Math.min(pages, Math.max(1, n)) - 1;
}

/** How many pages a list of `total` rows takes at `size` a page (at least one). */
export function pageCount(total: number, size: number): number {
  return Math.max(1, Math.ceil(total / Math.max(1, size)));
}

/** How many of a list's filters are set (G-PCC-PW5): the count a folded filter button shows. An empty value is unset. */
export function activeFilters(values: Record<string, string | undefined>): number {
  return Object.values(values).filter((v) => typeof v === 'string' && v !== '').length;
}

/** An entity's page sizes (its meta's `paging`): the usual one, those a reader may choose, the largest allowed. */
export type Paging = { size: number; sizes: number[]; max: number };
const NO_PAGING: Paging = { size: 25, sizes: [], max: 200 };

/** The page size of a list and the sizes its reader may choose (ds-paging-web): the reader's choice when it is one of
 *  them, else the page's own (`page_size`), else the agency's; never above the largest one. The list's own size is
 *  always among the choices; an agency that offers none leaves none. */
export function pageSizes(own: number | undefined, paging: Paging | undefined, chosen: string): { size: number; sizes: number[] } {
  const { size, sizes, max } = paging ?? NO_PAGING;
  const usual = Math.min(own ?? size, max);
  const offered = sizes.length ? [...new Set([...sizes, usual])].filter((n) => n <= max).sort((a, b) => a - b) : [];
  const n = Number(chosen);
  return { size: offered.includes(n) ? n : usual, sizes: offered };
}

/** The page that holds the first row now shown once a page has `to` rows: the reader keeps their place. */
export function pageAtSize(page: number, from: number, to: number): number {
  return Math.floor((page * from) / Math.max(1, to));
}
