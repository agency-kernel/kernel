// `import@1` state shared by the web and native renderers: the entity meta, the template, the parsed file mapped to
// items, the bulk create job and its per-row results. Rows are numbered as in the file (the header is row 1).
import { useEffect, useState } from 'react';
import { formValues, interpolate, type BulkJob, type EntityMeta, type RecordsApi } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { IMPORT_MAX_ROWS } from '@s4/schema';
import { runJob } from '../bulk-bar/client.ts';
import { mapRows, parse, readRefRows, refIndex, template, type Mapped, type RefLookup, type RefPage } from './csv.ts';

export type RowResult = { row: number; ok: boolean; text: string };
export type Phase = { at: 'idle' } | { at: 'ready'; mapped: Mapped } | { at: 'running'; mapped: Mapped; count: number } | { at: 'finished'; results: RowResult[]; error?: string };

export function useImport(node: any, ctx: RenderCtx) {
  const p = node.props;
  const [entity, command] = String(p.command ?? '').split('.');
  const api = ctx.api as RecordsApi;
  const [meta, setMeta] = useState<EntityMeta | null>(null);
  // The server's answer to "may this reader create here" (null until known). The product app compiles every block
  // in (no compile-time access answers), so a reader who may not create is told apart here, not by pruning alone.
  const [allowed, setAllowed] = useState<boolean | null>(null);
  const [phase, setPhase] = useState<Phase>({ at: 'idle' });
  useEffect(() => {
    let on = true;
    if (api.kind === 'records' && entity) {
      api.meta(entity).then((m) => on && setMeta(m));
      api.canCreate(entity).then((c) => on && setAllowed(c));
    }
    return () => {
      on = false;
    };
  }, [entity]);
  // bindings read in the page's scope; a list of options for a multi-select field is sent as it is (G-PCA-14)
  const fixed = (): Record<string, string | string[]> => formValues(p.values, ctx.scope);
  // The template's columns: the entity's fields named by the block, less those the block fixes for every row.
  const fields: string[] = (p.fields ?? []).filter((f: string) => meta?.fields.some((x) => x.name === f) && !(f in fixed()));
  const label = (f: string) => meta?.fields.find((x) => x.name === f)?.label ?? f;
  const reason = (code: string, params: Record<string, string> = {}) =>
    interpolate(ctx.s(`reason.${code}`, meta?.messages?.[`reason.${code}`] ?? IMPORT_TEXT[code] ?? code), { ...params, ...(params.field ? { field: label(params.field) } : {}) });
  const load = async (text: string) => {
    if (!meta) return;
    const refs = await refIndexes();
    setPhase({ at: 'ready', mapped: mapRows(parse(text), fields, meta, fixed(), p.max_rows ?? IMPORT_MAX_ROWS, refs) });
  };
  // G-PCA-4: the records each reference column may name, read under the reader's own view: a field the template
  // keeps, whose query lists the entity the field references (any other spec is left out: its cells go as written)
  const refIndexes = async (): Promise<Record<string, RefLookup>> => {
    const out: Record<string, RefLookup> = {};
    for (const [f, spec] of Object.entries((p.refs ?? {}) as Record<string, { query: string; value?: string; label?: string; code?: string }>)) {
      const target = meta?.fields.find((x) => x.name === f)?.ref;
      if (!fields.includes(f) || !target || api.queries?.[spec.query]?.entity !== target) continue;
      const rows = await readRefRows((offset) => api.query(spec.query, { limit: String(REF_PAGE), offset: String(offset) }) as Promise<RefPage>, REF_ROWS, f);
      out[f] = Array.isArray(rows) ? refIndex(rows, spec) : rows;
    }
    return out;
  };
  const submit = async () => {
    if (phase.at !== 'ready' || !phase.mapped.items.length) return;
    const mapped = phase.mapped;
    setPhase({ at: 'running', mapped, count: 0 });
    const r = await runJob(api, entity, command, mapped.items.map((it) => ({ fields: it.fields })), { onProgress: (j: BulkJob) => setPhase({ at: 'running', mapped, count: j.results.length }) });
    ctx.refresh?.();
    if (!r.ok) return setPhase({ at: 'finished', results: [], error: reason(r.error.code, r.error.params) });
    const byItem = new Map(r.job.results.map((x) => [x.item, x]));
    setPhase({
      at: 'finished',
      results: mapped.items.map((it, i) => {
        const x = byItem.get(i);
        if (!x) return { row: it.row, ok: false, text: ctx.s('import.not_run', 'Not run yet') };
        return x.outcome === 'ok' ? { row: it.row, ok: true, text: ctx.s('import.ok', 'Added') } : { row: it.row, ok: false, text: reason(x.code ?? 'import.refused', x.params ?? {}) };
      }),
    });
  };
  return { meta, allowed: allowed === true, fields, label, phase, load, submit, reset: () => setPhase({ at: 'idle' }), reason, template: meta ? template(fields, meta) : '' };
}

/** Most records one reference column is looked up among (G-PCA-4): a site or a group list, read page by page. */
const REF_ROWS = 1000;
const REF_PAGE = 200;

/** English fallbacks of the block's own reasons until core i18n has them (lane F). */
const IMPORT_TEXT: Record<string, string> = {
  'import.ref_unknown': 'Row {row}: "{value}" names no {field} you can see; the row is left out.',
  'import.ref_ambiguous': 'Row {row}: "{value}" names more than one {field}; give its code. The row is left out.',
  'import.ref_list_too_long': 'You can see more than {max} {field} records, too many to look names up; rows that fill this column are left out.',
  'import.empty': 'The file is empty.',
  'import.unknown_column': 'Column "{column}" is not one of the template\'s; it is left out.',
  'import.too_many_rows': 'The file has {count} rows; at most {max} can be imported at once.',
  'import.value_not_option': 'Row {row}: "{value}" is not one of the choices of {field}; the row is left out.',
  'import.refused': 'Refused',
};
