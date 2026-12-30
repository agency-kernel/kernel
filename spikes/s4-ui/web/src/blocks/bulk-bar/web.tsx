// `bulk-bar@1` on the web: shown while the target table has selected rows (and after a job, with its outcome): the
// count, one button per action (an action with `confirm` asks first), progress, then "n done, m refused" with each
// refusal's reason. A selection larger than one job carries is refused before anything is sent. An action that asks
// (G-PCW-40) opens a small form first: its values are sent on every item, and its button is the confirmation.
import { useState } from 'react';
import { countText, interpolate, type EntityMeta } from '@s4/runtime';
import { useHoldPopups, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { RefPicker } from '../../records-blocks.tsx';
import { BULK_MAX_ITEMS } from '@s4/schema';
import { useBulkBar, useEveryRows, type Asked } from './hooks.ts';
import { askedValues, dependentsOf, without } from './logic.ts';
import './styles.css';

/** One asked value: a list, a day, a yes/no or a text, as the meta types it; a reference with the form's ref-picker,
 *  a detail over several lines (G-PCW-50). */
function AskInput({ a, value, set, ctx, shown, values, picked, meta }: { a: Asked; value: unknown; set: (v: unknown, label?: string) => void; ctx: RenderCtx; shown?: string; values: Record<string, unknown>; picked: { rows?: Record<string, unknown>[]; error?: string } | null; meta: EntityMeta | null }) {
  // G-PCW-57: a list that depends on each row offers what fits every picked row, once they are read
  if (a.picker && a.every && !picked?.rows) return picked?.error ? <span role="alert">{picked.error}</span> : <span role="status">{ctx.s('bulk.reading_rows', 'Reading the picked rows…')}</span>;
  if (a.picker) return <RefPicker m={a.m} f={{ field: a.field, picker: a.picker }} id={`ask-${a.field}`} ctx={ctx} value={value} label={shown} meta={meta} values={values} every={a.every ? picked?.rows : undefined} set={(v, l) => set(v ?? undefined, l)} />;
  if (a.multiline) return <textarea value={String(value ?? '')} required={a.required} rows={3} onChange={(e) => set(e.target.value || undefined)} />;
  if (a.options.length)
    return (
      <select value={String(value ?? '')} required={a.required} onChange={(e) => set(e.target.value || undefined)}>
        <option value="" />
        {a.options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    );
  if (a.type === 'bool') return <input type="checkbox" checked={(value ?? a.start) === true} onChange={(e) => set(e.target.checked)} />;
  return <input type={a.type === 'date' ? 'date' : 'text'} value={String(value ?? '')} required={a.required} onChange={(e) => set(e.target.value || undefined)} />;
}

export function BulkBar({ node, ctx }: NodeProps) {
  const b = useBulkBar(node, ctx);
  const [asking, setAsking] = useState<any>(null);
  const [answers, setAnswers] = useState<Record<string, unknown>>({});
  const [picked, setPicked] = useState<Record<string, string>>({});
  useHoldPopups(Object.keys(answers).length > 0); // ADR 036: no popup over a half-filled action
  const close = () => (setAsking(null), setAnswers({}), setPicked({}));
  const asked = asking ? b.asks(asking) : [];
  // G-PCW-57: the picked rows a list by row reads; a choice made for another selection is taken back
  const every = asked.filter((x) => x.every).map((x) => x.field);
  const rows = useEveryRows(b, asking, () => (setAnswers((cur) => without(cur, every)), setPicked((cur) => without(cur, every))));
  const ready = asked.every((x) => (!x.required || (answers[x.field] !== undefined && answers[x.field] !== '')) && (!x.every || !!rows?.rows));
  /** Sets an answer; a new value takes back the choices whose list depends on it. */
  const put = (f: string, v: unknown, l?: string) => {
    const gone = answers[f] === v ? [] : dependentsOf(asked, f);
    setAnswers((cur) => ({ ...without(cur, gone), [f]: v }));
    setPicked((cur) => ({ ...without(cur, gone), ...(l !== undefined ? { [f]: l } : {}) }));
  };
  if (!b.entity || (!b.ids.length && !b.result)) return null;
  const actions: any[] = node.props.actions ?? [];
  const s = b.summary;
  return (
    <div className="block bulk-bar" data-node={node.id} role="region" aria-label={ctx.s('bulk.title', 'Selected rows')} aria-busy={!!b.busy || undefined}>
      {b.ids.length > 0 && (
        <>
          <span className="bulk-count" role="status">
            {countText(ctx, 'bulk.selected', b.ids.length, '{n} selected')}
          </span>
          {b.tooMany ? (
            <span role="alert">{interpolate(ctx.s('bulk.too_many', 'At most {max} rows at once.'), { max: String(BULK_MAX_ITEMS) })}</span>
          ) : asking ? (
            <form className="bulk-confirm" role="group" aria-label={b.labelOf(asking)} onSubmit={(e) => (e.preventDefault(), ready && (b.run(asking, answers), close()))}
              // Enter in a picker's search box searches (its options), never sends the action with the pick before it
              onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLElement).getAttribute('role') === 'combobox' && e.preventDefault()}>
              {asking.confirm && <span>{asking.confirm}</span>}
              {asked.map((x) => (
                <label key={x.field} data-ask={x.field}>
                  <span>{x.label}</span>
                  <AskInput a={x} ctx={ctx} value={answers[x.field]} shown={picked[x.field]} meta={b.meta} values={askedValues(b.fixed(asking), without(answers, [x.field]))} picked={rows} set={(v, l) => put(x.field, v, l)} />
                </label>
              ))}
              <button type="submit" className={asking.danger ? 'btn danger bulk-send-danger' : 'btn primary'} disabled={!ready}>
                {b.labelOf(asking)}
              </button>
              <button type="button" className="btn" onClick={close}>
                {ctx.s('bulk.back', 'Back')}
              </button>
            </form>
          ) : (
            actions.map((a) => {
              // G-PCW-51: an action no picked row passes is disabled, and says why
              const none = b.concernedOf(a).run.length === 0;
              const why = `bulk-none-${node.id}-${b.keyOf(a)}`;
              return (
                <span key={b.keyOf(a)} className="bulk-action">
                  <button type="button" className={`btn${a.danger ? ' danger' : ''}`} disabled={!!b.busy || none} aria-describedby={none ? why : undefined} data-command={b.keyOf(a)} onClick={() => (a.confirm || a.ask ? setAsking(a) : b.run(a))}>
                    {b.labelOf(a)}
                  </button>
                  {none && (
                    <span id={why} className="bulk-none">
                      {ctx.s('bulk.none_concerned', 'None of the picked rows')}
                    </span>
                  )}
                </span>
              );
            })
          )}
        </>
      )}
      {b.result?.error && <p role="alert">{b.result.error}</p>}
      {s && (
        <div className="bulk-result" role="status">
          {s.pending > 0 ? (
            <progress max={b.result!.job!.total} value={b.result!.job!.total - s.pending} />
          ) : (
            <p>{interpolate(ctx.s('bulk.summary', '{ok} succeeded, {refused} refused'), { ok: String(s.ok), refused: String(s.refused.length) })}</p>
          )}
          {(b.result?.left?.length ?? 0) > 0 && (
            <>
              <p>{countText(ctx, 'bulk.left_out', b.result!.left!.length, '{n} not concerned, left out:')}</p>
              <ul className="bulk-left">
                {b.result!.left!.map((r) => (
                  <li key={r.id} data-left={r.id}>
                    {r.name}
                  </li>
                ))}
              </ul>
            </>
          )}
          {s.refused.length + s.skipped.length > 0 && (
            <ul>
              {s.refused.map((r) => (
                <li key={r.id} data-id={r.id} data-reason={r.code}>
                  {b.reason(r.code, r.params)}
                </li>
              ))}
              {s.skipped.map((r) => (
                <li key={`left-${r.id}`} data-id={r.id} data-left-out={r.at.length}>
                  {b.leftOut(r.at)}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </div>
  );
}
