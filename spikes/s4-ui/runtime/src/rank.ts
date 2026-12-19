/**
 * G47: the position of each row of a ranked list. Rows come sorted by the list; a row's rank is the list offset plus
 * its index plus one, and rows whose `by` value equals the previous row's share its rank (1, 2, 2, 4). A page starts
 * a new run: a tie across a page boundary is not seen (the first row of a page takes offset + 1). Without `by`, every
 * row is its own rank.
 */
export function ranks(rows: Record<string, unknown>[], by: string | undefined, offset: number): number[] {
  const out: number[] = [];
  rows.forEach((row, i) => {
    const same = by !== undefined && i > 0 && row[by] !== undefined && row[by] !== null && row[by] === rows[i - 1][by];
    out.push(same ? out[i - 1] : offset + i + 1);
  });
  return out;
}

/** The field a rank follows: the declared `by`, else the list's sort field (without its direction). */
export function rankField(rank: { by?: string } | undefined, sort: string | undefined): string | undefined {
  if (!rank) return undefined;
  return rank.by ?? (sort ? sort.replace(/^-/, '') : undefined);
}

/** The podium place of a rank (1 to `podium`, default 3), or undefined. */
export function podiumOf(rank: number, podium = 3): number | undefined {
  return rank >= 1 && rank <= podium ? rank : undefined;
}
