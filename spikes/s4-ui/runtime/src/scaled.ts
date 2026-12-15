// Integers of hundredths shown and entered as decimals (G63): `money_cents` (an amount in cents, shown in the tenant's
// currency with two decimals: cents means a currency of two decimals; one with none or three, such as JPY or KWD, is
// not for this format) and `hundredths` (150 reads 1.5, e.g. hours of staff time). One place for both ways, so a value
// read back is the value written; the parse works on the text, never through a float, so 0.29 is 29 exactly.

/** The integer stored for one unit (two decimals). */
export const SCALE = 100;

const intOf = (v: unknown): number | null => {
  const n = typeof v === 'number' ? v : typeof v === 'string' && /^-?\d+$/.test(v.trim()) ? Number(v) : NaN;
  return Number.isSafeInteger(n) ? n : null;
};

/** The decimal of a stored integer of hundredths (`12345` -> `123.45`), for display; null when it is not a whole
 *  number (a value the field never holds is never turned into one). */
export function scaledNumber(v: unknown): number | null {
  const n = intOf(v);
  return n === null ? null : n / SCALE;
}

/** The decimal and group separators of a locale. */
function separators(locale: string): { decimal: string; group: string } {
  let decimal = '.';
  let group = ',';
  try {
    for (const p of new Intl.NumberFormat(locale).formatToParts(12345.6)) {
      if (p.type === 'decimal') decimal = p.value;
      if (p.type === 'group') group = p.value;
    }
  } catch {}
  return { decimal, group };
}

/** The text an input shows for a stored integer: the locale's decimal separator, no grouping, two decimals for money
 *  (`1234.5` reads `1234,50` in French), as few as needed otherwise. Empty for a null or a value that is not a whole
 *  number. */
export function scaledInputText(v: unknown, locale: string, money: boolean): string {
  const n = intOf(v);
  if (n === null) return '';
  const abs = Math.abs(n);
  let frac = String(abs % SCALE).padStart(2, '0');
  if (!money) frac = frac.replace(/0+$/, '');
  const { decimal } = separators(locale);
  return `${n < 0 ? '-' : ''}${Math.floor(abs / SCALE)}${frac ? decimal + frac : ''}`;
}

/** The stored integer of a typed decimal, in the reader's locale: its decimal separator or a dot marks the decimals, at
 *  most two. A group separator (the locale's, or a space) is taken only between groups of exactly three digits before
 *  the decimals (`1,234.5`, `1 234,5`): anywhere else it is refused, never dropped, so a comma typed as a decimal mark
 *  in English (`12,5`) is not read as 125. `1,005` in English is one thousand and five (a grouping, as written).
 *  Empty is null (the field cleared); a negative, a third decimal or anything not a number is undefined (not a value
 *  yet). Exact: computed on the digits. */
export function scaledOf(text: string, locale: string): number | null | undefined {
  const { decimal, group } = separators(locale);
  let t = text.trim();
  if (t === '') return null;
  if (decimal !== '.') {
    if (t.includes(decimal) && t.includes('.')) return undefined;
    t = t.split(decimal).join('.');
  }
  const m = /^([^.]+)(?:\.(\d{0,2}))?$/.exec(t);
  if (!m) return undefined;
  const seps = [' ', '\u00a0', '\u202f', ...(group !== decimal && group !== '.' ? [group] : [])];
  const groups = m[1].split(new RegExp(`[${seps.map((c) => c.replace(/[\]\\^-]/g, '\\$&')).join('')}]`));
  if (groups.length === 1 ? !/^\d+$/.test(groups[0]) : !/^\d{1,3}$/.test(groups[0]) || groups.slice(1).some((g) => !/^\d{3}$/.test(g))) return undefined;
  const n = Number(groups.join('')) * SCALE + Number((m[2] ?? '').padEnd(2, '0'));
  return Number.isSafeInteger(n) ? n : undefined;
}
