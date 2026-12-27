// `compare@1` logic, shared by the web and native renderers and the unit tests. No I/O here.

/** The records asked for when the block names no `max`. */
export const COMPARE_DEFAULT = 4;

/** The list controls the block sends: only as many records as it draws. */
export const compareArgs = (p: { max?: number }): Record<string, string> => ({ limit: String(p.max ?? COMPARE_DEFAULT) });

/** How many records of the list are not drawn: 0 when all are, or when the list gives no total. */
export const leftOut = (res: { rows: readonly unknown[]; total?: number }): number => Math.max(0, (res.total ?? 0) - res.rows.length);
