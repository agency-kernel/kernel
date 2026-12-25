// `import@1` state shared by the web and native renderers: the entity meta, the template, the parsed file mapped to
// items, the bulk create job and its per-row results. Rows are numbered as in the file (the header is row 1).
import { useEffect, useRef, useState } from 'react';
import { formValues, interpolate, type BulkJob, type EntityMeta, type RecordsApi } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { IMPORT_MAX_ROWS } from '@s4/schema';
import { runJob } from '../bulk-bar/client.ts';
import { mapRows, parseCsv, readRefRows, refIndex, sheetColumns, template, type Mapped, type RefLookup, type RefPage } from './csv.ts';
import { isXlsx, MAX_FILE, readXlsx, SheetError, writeTemplate, type Sheet } from './sheet.ts';

export type RowResult = { row: number; ok: boolean; text: string };
export type Phase = { at: 'idle'; error?: string } | { at: 'ready'; mapped: Mapped; tried?: RowResult[]; error?: string } | { at: 'running'; mapped: Mapped; count: number; preview: boolean } | { at: 'finished'; results: RowResult[]; error?: string };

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
      api.canCreate(entity).then((c) => on && setAllowed(c));
    }
    return () => {
      on = false;
    };
  }, [entity]);
  useEffect(() => {
    let on = true;
    if (api.kind === 'records' && entity) api.meta(entity).then((m) => on && setMeta(m));
    return () => {
      on = false;
    };
  // a refused meta is not kept: the page's Retry (ctx.tick) asks again; a kept one costs no request (rev6 #223)
  }, [entity, ctx.tick]);
  // bindings read in the page's scope; a list of options for a multi-select field is sent as it is (G-PCA-14)
  const fixed = (): Record<string, string | string[]> => formValues(p.values, ctx.scope);
  // The template's columns: the entity's fields named by the block, less those the block fixes for every row.
  // The agency's own columns, when it set some, replace the page's.
  const fields: string[] = (meta?.import?.columns?.length ? meta.import.columns : (p.fields ?? [])).filter((f: string) => meta?.fields.some((x) => x.name === f) && !(f in fixed()));
  const label = (f: string) => meta?.fields.find((x) => x.name === f)?.label ?? f;
  const reason = (code: string, params: Record<string, string> = {}) =>
    interpolate(ctx.s(`reason.${code}`, meta?.messages?.[`reason.${code}`] ?? IMPORT_TEXT[code] ?? code), { ...params, ...(params.field ? { field: label(params.field) } : {}) });
  const max = Math.min(p.max_rows ?? Infinity, meta?.import?.max_rows ?? IMPORT_MAX_ROWS);
  // Counts the files chosen: reading takes a while, and a file read late must not replace the one chosen after it.
  const chosen = useRef(0);
  const check = async (read: () => Sheet | Promise<Sheet>) => {
    const mine = ++chosen.current;
    const show = (to: Phase) => mine === chosen.current && setPhase(to);
    show({ at: 'idle' }); // the rows of the file before are not offered meanwhile
    try {
      const { rows, at } = await read();
      const refs = await refIndexes();
      if (meta) show({ at: 'ready', mapped: mapRows(rows, fields, meta, fixed(), max, refs, at) });
    } catch (e) {
      if (!(e instanceof SheetError)) throw e;
      show({ at: 'idle', error: reason(e.code) });
    }
  };
  const load = (text: string) => check(() => parseCsv(text));
  /** A chosen file, Excel or CSV by its first bytes, whatever its name says. */
  const loadFile = (file: Blob) =>
    check(async () => {
      if (file.size > MAX_FILE) throw new SheetError('import.too_large');
      const bytes = new Uint8Array(await file.arrayBuffer());
      return isXlsx(bytes) ? readXlsx(bytes) : parseCsv(new TextDecoder().decode(bytes));
    });
  const workbook = async () => (meta ? writeTemplate(sheetColumns(fields, meta, await refIndexes()), max) : new Uint8Array());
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
  /** One line per row of the file, in its order: the server's answer, or why the row was never sent. */
  const lines = (mapped: Mapped, job: BulkJob, passed: string): RowResult[] => {
    const byItem = new Map(job.results.map((x) => [x.item, x]));
    const sent = new Set(mapped.items.map((it) => it.row));
    const answered = mapped.items.map((it, i) => {
      const x = byItem.get(i);
      if (!x) return { row: it.row, ok: false, text: ctx.s('import.not_run', 'Not run yet') };
      if (x.outcome === 'ok') return { row: it.row, ok: true, text: passed };
      const all = x.errors?.length ? x.errors : [{ code: x.code ?? 'import.refused', params: x.params ?? {} }];
      return { row: it.row, ok: false, text: all.map((e) => said(e.code, e.params, mapped)).join(' ') };
    });
    // a row left out in the page has one line too, with every reason
    const left = new Map<number, string[]>();
    for (const x of mapped.problems) if (x.row > 1 && !sent.has(x.row)) left.set(x.row, [...(left.get(x.row) ?? []), reason(x.code, x.params)]);
    const kept = [...left].map(([row, why]) => ({ row, ok: false, text: why.join(' ') }));
    return [...answered, ...kept].sort((a, b) => a.row - b.row);
  };
  // a refusal naming another item of the job (`like_item`) names its row of the file
  const said = (code: string, params: Record<string, string> = {}, mapped: Mapped) => {
    const like = params.like_item === undefined ? undefined : mapped.items[Number(params.like_item)]?.row;
    return like === undefined ? reason(code, params) : interpolate(ctx.s('import.like_row', '{reason} (as in row {row})'), { reason: reason(code, params), row: String(like) });
  };
  const run = async (preview: boolean) => {
    if (phase.at !== 'ready' || !phase.mapped.items.length) return;
    const mapped = phase.mapped;
    setPhase({ at: 'running', mapped, count: 0, preview });
    const items = mapped.items.map((it) => ({ fields: it.fields }));
    const r = await runJob(api, entity, command, items, { dryRun: preview, maxPolls: 120 + items.length, onProgress: (j: BulkJob) => setPhase({ at: 'running', mapped, count: j.results.length, preview }) });
    if (preview) return setPhase(r.ok ? { at: 'ready', mapped, tried: lines(mapped, r.job, ctx.s('import.would_add', 'Can be added')) } : { at: 'ready', mapped, error: reason(r.error.code, r.error.params) });
    ctx.refresh?.();
    if (!r.ok) return setPhase({ at: 'finished', results: [], error: reason(r.error.code, r.error.params) });
    setPhase({ at: 'finished', results: lines(mapped, r.job, ctx.s('import.ok', 'Added')) });
  };
  // a job that runs goes on without the page's dialog, and shows where it stands when opened again
  const reset = () => {
    chosen.current++; // a file still being read is given up
    setPhase((now) => (now.at === 'running' ? now : { at: 'idle' }));
  };
  return { meta, allowed: allowed === true, fields, label, phase, load, loadFile, workbook, max, preview: () => run(true), submit: () => run(false), reset, reason, template: meta ? template(fields, meta) : '' };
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
  'import.unreadable': 'This file cannot be read. Save it as .xlsx or CSV and try again.',
  'import.too_large': 'This file is too large.',
  'import.unknown_column': 'Column "{column}" is not one of the template\'s; it is left out.',
  'import.too_many_rows': 'The file has {count} rows; at most {max} can be imported at once.',
  'import.value_not_option': 'Row {row}: "{value}" is not one of the choices of {field}; the row is left out.',
  'import.refused': 'Refused',
};
