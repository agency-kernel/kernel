// `bulk-bar@1` on the web: shown while the target table has selected rows (and after a job, with its outcome): the
// count, one button per action (an action with `confirm` asks first), progress, then "n done, m refused" with each
// refusal's reason. A selection larger than one job carries is refused before anything is sent.
import { useState } from 'react';
import { interpolate } from '@s4/runtime';
import type { NodeProps } from '@s4/runtime/host';
import { BULK_MAX_ITEMS } from '@s4/schema';
import { useBulkBar } from './hooks.ts';
import './styles.css';

export function BulkBar({ node, ctx }: NodeProps) {
  const b = useBulkBar(node, ctx);
  const [asking, setAsking] = useState<any>(null);
  if (!b.entity || (!b.ids.length && !b.result)) return null;
  const actions: any[] = node.props.actions ?? [];
  const s = b.summary;
  return (
    <div className="block bulk-bar" data-node={node.id} role="region" aria-label={ctx.s('bulk.title', 'Selected rows')} aria-busy={!!b.busy || undefined}>
      {b.ids.length > 0 && (
        <>
          <span className="bulk-count" role="status">
            {interpolate(ctx.s('bulk.selected', '{n} selected'), { n: String(b.ids.length) })}
          </span>
          {b.tooMany ? (
            <span role="alert">{interpolate(ctx.s('bulk.too_many', 'At most {max} rows at once.'), { max: String(BULK_MAX_ITEMS) })}</span>
          ) : asking ? (
            <span className="bulk-confirm" role="group" aria-label={b.labelOf(asking)}>
              <span>{asking.confirm}</span>
              <button type="button" className={`btn primary${asking.danger ? ' danger' : ''}`} onClick={() => (setAsking(null), b.run(asking))}>
                {b.labelOf(asking)}
              </button>
              <button type="button" className="btn" onClick={() => setAsking(null)}>
                {ctx.s('bulk.back', 'Back')}
              </button>
            </span>
          ) : (
            actions.map((a) => (
              <button key={a.command} type="button" className={`btn${a.danger ? ' danger' : ''}`} disabled={!!b.busy} data-command={a.command} onClick={() => (a.confirm ? setAsking(a) : b.run(a))}>
                {b.labelOf(a)}
              </button>
            ))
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
          {s.refused.length > 0 && (
            <ul>
              {s.refused.map((r) => (
                <li key={r.id} data-id={r.id} data-reason={r.code}>
                  {b.reason(r.code, r.params)}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </div>
  );
}
