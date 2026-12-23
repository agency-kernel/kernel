// `widget-card@1` (G-UIK-4): a row's title and meta texts, as the other record blocks draw a value (rev6 #59): an
// option or state by its label, a date or timestamp in the reader's format and zone (never the raw ISO text), a
// decimal in its digits. Platform-neutral: the web and native renderers both draw these texts.
import { cardFieldFormat, type EntityMeta } from '@s4/runtime';
import { display, formatOptions } from '../../../../native/src/blocks/records/logic.ts';

type Row = Record<string, unknown>;
type List = { title: string; meta?: string[] };

/** The text of one field of a row, from the entity metadata. */
export const fieldText = (row: Row, field: string, meta: EntityMeta | null, locale: string, doc: unknown): string =>
  row[field] === null || row[field] === undefined || row[field] === '' ? '' : display(meta, field, row[field], cardFieldFormat(field, undefined, meta), locale, formatOptions(doc));

/** A row's title text and its meta texts (empty ones left out), joined by " · ". */
export function rowTexts(row: Row, l: List, meta: EntityMeta | null, locale: string, doc: unknown): { title: string; meta: string } {
  const metas = (l.meta ?? []).map((f) => fieldText(row, f, meta, locale, doc)).filter((t) => t !== '');
  return { title: fieldText(row, l.title, meta, locale, doc), meta: metas.join(' · ') };
}
