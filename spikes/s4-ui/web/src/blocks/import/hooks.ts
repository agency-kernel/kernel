// `import@1` state shared by the web and native renderers: the entity meta, the template, the parsed file mapped to
// items, the bulk create job and its per-row results. Rows are numbered as in the file (the header is row 1).
import { useEffect, useState } from 'react';
import { evalArgs, interpolate, type BulkJob, type EntityMeta, type RecordsApi } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { IMPORT_MAX_ROWS } from '@s4/schema';
import { runJob } from '../bulk-bar/client.ts';
import { mapRows, parse, template, type Mapped } from './csv.ts';

export type RowResult = { row: number; ok: boolean; text: string };
export type Phase = { at: 'idle' } | { at: 'ready'; mapped: Mapped } | { at: 'running'; mapped: Mapped; count: number } | { at: 'finished'; results: RowResult[]; error?: string };

export function useImport(node: any, ctx: RenderCtx) {
  const p = node.props;
  const [entity, command] = String(p.command ?? '').split('.');
  const api = ctx.api as RecordsApi;
  const [meta, setMeta] = useState<EntityMeta | null>(null);
  const [phase, setPhase] = useState<Phase>({ at: 'idle' });
  useEffect(() => {
    let on = true;
    if (api.kind === 'records' && entity) api.meta(entity).then((m) => on && setMeta(m));
    return () => {
      on = false;
    };
  }, [entity]);
  const fields: string[] = (p.fields ?? []).filter((f: string) => meta?.fields.some((x) => x.name === f));
  const label = (f: string) => meta?.fields.find((x) => x.name === f)?.label ?? f;
  const reason = (code: string, params: Record<string, string> = {}) =>
    interpolate(ctx.s(`reason.${code}`, meta?.messages?.[`reason.${code}`] ?? IMPORT_TEXT[code] ?? code), { ...params, ...(params.field ? { field: label(params.field) } : {}) });
  const load = (text: string) => {
    if (!meta) return;
    setPhase({ at: 'ready', mapped: mapRows(parse(text), fields, meta, evalArgs(p.values, ctx.scope), p.max_rows ?? IMPORT_MAX_ROWS) });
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
  return { meta, fields, label, phase, load, submit, reset: () => setPhase({ at: 'idle' }), reason, template: meta ? template(fields, meta) : '' };
}

/** English fallbacks of the block's own reasons until core i18n has them (lane F). */
const IMPORT_TEXT: Record<string, string> = {
  'import.empty': 'The file is empty.',
  'import.unknown_column': 'Column "{column}" is not one of the template\'s; it is left out.',
  'import.too_many_rows': 'The file has {count} rows; at most {max} can be imported at once.',
  'import.refused': 'Refused',
};
