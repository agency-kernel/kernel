// The `decimal` field type (x-decimal-ui): a number with a declared scale (`rules.scale`, 0..6 decimals), kept by the
// kernel as numeric(18, scale) and carried on the wire as a JSON string with exactly `scale` decimals (`"12.50"`; an
// integer JSON number is also accepted from the server). Never a float: every function here works on the text, so a
// value read back is the value written, and the reader's input is never rounded (more decimals than the scale are
// refused, as the kernel refuses them with `field.decimal_scale`).
import { localeDigits, separators } from './scaled.ts';

/** The most digits a decimal holds, all places together (numeric(18, scale)). */
export const DECIMAL_PRECISION = 18;
/** The largest scale a field may declare. */
export const DECIMAL_MAX_SCALE = 6;

/** A field's declared scale, when it is a whole number from 0 to `DECIMAL_MAX_SCALE`; else null (not a decimal field
 *  the UI can enter: it shows the value as text and sends the text as typed). */
export function decimalScale(rules: { scale?: unknown } | null | undefined): number | null {
  const s = rules?.scale;
  return typeof s === 'number' && Number.isInteger(s) && s >= 0 && s <= DECIMAL_MAX_SCALE ? s : null;
}

/** Sign, integer digits (no leading zero but one) and decimals of a value as the server sends it: a canonical string
 *  (`"-12.50"`) or a whole JSON number. Null for anything else (a float, an exponent, text). */
function partsOf(v: unknown): { negative: boolean; int: string; frac: string } | null {
  const t = typeof v === 'number' ? (Number.isSafeInteger(v) ? String(v) : '') : typeof v === 'string' ? v.trim() : '';
  const m = /^(-?)(\d+)(?:\.(\d+))?$/.exec(t);
  if (!m) return null;
  return { negative: m[1] === '-', int: m[2].replace(/^0+(?=\d)/, ''), frac: m[3] ?? '' };
}

/** The canonical text of digits at a scale: exactly `scale` decimals, no `-0`; null when it has more decimals than the
 *  scale (never rounded) or more digits than the field holds. */
function canonical(d: { negative: boolean; int: string; frac: string }, scale: number): string | null {
  if (d.frac.length > scale) return null;
  const int = d.int.replace(/^0+(?=\d)/, '');
  if (int.length > DECIMAL_PRECISION - scale) return null;
  const frac = d.frac.padEnd(scale, '0');
  const zero = /^0+$/.test(int + frac);
  return `${d.negative && !zero ? '-' : ''}${int}${scale ? `.${frac}` : ''}`;
}

/** A served value as its canonical text at the scale (`"12.5"` at scale 2 reads `"12.50"`); null when it is not one. */
export function decimalCanonical(v: unknown, scale: number): string | null {
  const d = partsOf(v);
  return d ? canonical(d, scale) : null;
}

/** The value of a typed decimal in the reader's locale (group and decimal separators as `localeDigits` reads them),
 *  as the canonical text the server takes. Empty is null (the field cleared); text that is not a number, more
 *  decimals than the scale or more digits than the field holds is undefined (not a value). */
export function decimalOf(text: string, locale: string, scale: number): string | null | undefined {
  const d = localeDigits(text, locale);
  if (!d) return d;
  return canonical(d, scale) ?? undefined;
}

/** The text an input shows for a value: the locale's decimal separator, no grouping, the scale's decimals (`12.50` in
 *  French reads `12,50`). A value that is not a decimal shows as it is (the server's text, never a guess). */
export function decimalInputText(v: unknown, locale: string, scale: number): string {
  if (v === null || v === undefined || v === '') return '';
  const c = decimalCanonical(v, scale);
  if (c === null) return String(v);
  const { decimal } = separators(locale);
  return c.replace('.', decimal);
}

/** A value for display: the integer part grouped in the locale, the scale's decimals after the locale's decimal
 *  separator (`1234.50` reads `1,234.50` in English, `1 234,50` in French). Exact for every digit: the integer part is
 *  formatted as a BigInt, the decimals are the text's own. Null when it is not a decimal. */
export function decimalText(v: unknown, locale: string, scale?: number | null): string | null {
  const d = partsOf(v);
  if (!d) return null;
  const c = canonical(d, scale ?? d.frac.length);
  if (c === null) return null;
  const [int, frac] = c.replace(/^-/, '').split('.');
  let grouped = int;
  try {
    grouped = new Intl.NumberFormat(locale, { maximumFractionDigits: 0 }).format(BigInt(int));
  } catch {}
  const { decimal } = separators(locale);
  return `${c.startsWith('-') ? '-' : ''}${grouped}${frac !== undefined ? decimal + frac : ''}`;
}

/** What a decimal input holds for its text (lesson kgses-min-3: never a value the reader can no longer see): the
 *  canonical value; null when cleared; a number with more decimals or digits than the field takes as its digits with
 *  a dot (`12,505` -> `"12.505"`), so the server refuses it for its scale (`field.decimal_scale`); anything else the
 *  text as typed (`field.decimal_invalid`). Never rounded. */
export function decimalInput(text: string, locale: string, scale: number): string | null {
  const d = localeDigits(text, locale);
  if (d === null) return null;
  if (d === undefined) return text;
  return canonical(d, scale) ?? `${d.negative ? '-' : ''}${d.int}${d.frac ? `.${d.frac}` : ''}`;
}
