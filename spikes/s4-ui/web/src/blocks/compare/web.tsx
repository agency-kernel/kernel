// `compare@1` on the web (G-PCL-22): a table with one column per record and one row per field. Every cell names its
// record and its field (column and row headers), the field names stay in view while the columns scroll sideways. A phone
// has no room for columns: there each field is listed with its value in every record, as on native.
import { useRef } from 'react';
import { countText, fieldOf } from '@s4/runtime';
import { bindingArgs, useBinding, type NodeProps } from '@s4/runtime/host';
import { BlockState, ErrorState } from '../../block-state.tsx';
import { columnFormat } from '../../formats.tsx';
import { Cell, recordFieldLabel, useMeta } from '../../records-blocks.tsx';
import { compareArgs, leftOut } from './logic.ts';
import './styles.css';

export function CompareBlock({ node, ctx }: NodeProps) {
  const p = node.props;
  const meta = useMeta(ctx, p.query);
  const { res, loading } = useBinding(p, ctx, compareArgs(p));
  // The rows drawn answer this very question: while another page's record is being asked for, the ones before are gone
  // (its values are never read under the new record). The same question asked again (a command ran) keeps its rows.
  const asked = JSON.stringify([p.query, bindingArgs(p, ctx, compareArgs(p))]);
  const answered = useRef(asked);
  if (!loading) answered.current = asked;
  const waiting = loading && (answered.current !== asked || !!res.error);
  const value = (row: any, f: any) => <Cell ctx={ctx} meta={meta} row={row} field={fieldOf(f)} col={f} format={typeof f === 'string' ? undefined : f.format} {...columnFormat(f)} />;
  const more = leftOut(res);
  return (
    <section className="block compare" data-node={node.id} aria-busy={loading || undefined}>
      {p.title && <h2 id={`${node.id}-title`}>{p.title}</h2>}
      {waiting ? (
        <BlockState kind="loading" ctx={ctx} />
      ) : res.error ? (
        <ErrorState ctx={ctx} error={res.error} meta={meta} />
      ) : res.rows.length === 0 ? (
        loading ? <BlockState kind="loading" ctx={ctx} /> : <p data-empty>{p.empty?.label ?? ctx.s('table.empty')}</p>
      ) : (
        <>
          {ctx.sizeClass === 'compact' ? (
            p.sections.map((s: any, i: number) => (
              <div key={i} className="compare-list">
                {s.label && <h3>{s.label}</h3>}
                {s.fields.map((f: any) => (
                  <div key={fieldOf(f)} data-field={fieldOf(f)}>
                    {s.label ? <h4>{recordFieldLabel(ctx, meta, f)}</h4> : <h3>{recordFieldLabel(ctx, meta, f)}</h3>}
                    <dl>
                      {res.rows.map((r) => (
                        <div key={String(r.id)} data-record={String(r.id)}>
                          <dt>
                            {value(r, p.heading)}
                            {p.subheading && <> · {value(r, p.subheading)}</>}
                          </dt>
                          <dd>{value(r, f)}</dd>
                        </div>
                      ))}
                    </dl>
                  </div>
                ))}
              </div>
            ))
          ) : (
          <div className="compare-frame" role="region" tabIndex={0} aria-label={p.title ?? ctx.s('compare.title', 'Side by side')}>
            <table>
              <thead>
                <tr>
                  <th scope="col">
                    <span className="visually-hidden">{ctx.s('compare.field', 'Field')}</span>
                  </th>
                  {res.rows.map((r) => (
                    <th key={String(r.id)} scope="col" data-record={String(r.id)}>
                      <span className="compare-heading">{value(r, p.heading)}</span>
                      {p.subheading && <span className="compare-sub">{value(r, p.subheading)}</span>}
                    </th>
                  ))}
                </tr>
              </thead>
              {p.sections.map((s: any, i: number) => (
                <tbody key={i}>
                  {s.label && (
                    <tr className="compare-section">
                      <th scope="rowgroup" colSpan={res.rows.length + 1}>
                        {s.label}
                      </th>
                    </tr>
                  )}
                  {s.fields.map((f: any) => (
                    <tr key={fieldOf(f)} data-field={fieldOf(f)}>
                      <th scope="row">{recordFieldLabel(ctx, meta, f)}</th>
                      {res.rows.map((r) => (
                        <td key={String(r.id)}>{value(r, f)}</td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              ))}
            </table>
          </div>
          )}
          {more > 0 && (
            <p className="meta" role="status" data-left-out={more}>
              {countText(ctx, 'compare.left_out', more, '{n} more not shown')}
            </p>
          )}
        </>
      )}
    </section>
  );
}
