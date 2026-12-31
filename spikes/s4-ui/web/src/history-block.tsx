// The history block: the trail of one record (newest first) as the records API serves it, for any entity. Every
// label comes from the entity metadata (command and input labels, option and state labels) or the platform strings
// (plain writes, causes); the block names no entity, command, input or state.
import { bothTimes, changeFormat, changeText, formatValue, interpolate, namesNeeded, shownChanges, type EntityMeta, type FieldChange, type Row } from '@s4/runtime';
import { useBinding, useRecordNames, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { display, formatOptions, labelOf } from '../../native/src/blocks/records/logic.ts';
import { useMeta } from './records-blocks.tsx';
import { BlockState, ErrorState } from './block-state.tsx';

type Entry = Row & { id: string; at: string; action: string; by_me: boolean; cause: string; from_state?: string | null; to_state?: string | null; inputs?: Record<string, string> | null; changes?: FieldChange[] };

const stateLabel = (meta: EntityMeta | null, s: string | null | undefined) => (s ? (meta?.states.find((x) => x.value === s)?.label ?? s) : '');

/** An input's value as the user chose it: an option by its label, a timestamp in the reader's locale and zone. */
function inputValue(meta: EntityMeta | null, action: string, name: string, v: string, locale: string): string {
  const decl = (meta?.commands[action]?.inputs ?? []).find((i) => i.name === name);
  const opt = decl?.options.find((o) => o.value === v);
  if (opt) return opt.label;
  return formatValue(v, decl?.type === 'timestamp' ? 'datetime' : undefined, locale);
}

function actionLabel(ctx: RenderCtx, meta: EntityMeta | null, action: string): string {
  return meta?.commands[action]?.label ?? ctx.s(`history.action.${action}`, action);
}

export const HistoryBlock = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const meta = useMeta(ctx, p.query);
  const { res, loading } = useBinding(p, ctx);
  const rows = (res.rows as Entry[]).filter((e) => !p.actions || p.actions.includes(e.action));
  const names = useRecordNames(ctx.api, namesNeeded(rows, meta));
  const value = (c: FieldChange, side: 'from' | 'to') => changeText(meta, c, side, names, (f, v) => display(meta, f, v, changeFormat(f, meta), ctx.locale, formatOptions(ctx.doc)), ctx.s('history.unnamed', '(not shown)'));
  const truncated = (res.total ?? 0) > res.rows.length;
  return (
    <section className="block history" data-node={node.id} aria-label={p.title ?? ctx.s('history.title', 'History')} aria-busy={loading || undefined}>
      {p.title && <h2>{p.title}</h2>}
      {res.error ? <ErrorState ctx={ctx} error={res.error} meta={meta} /> : loading && rows.length === 0 ? <BlockState kind="loading" ctx={ctx} /> : null}
      {!res.error && !loading && rows.length === 0 && <p>{ctx.s('history.empty', 'No changes yet')}</p>}
      <ol className="history-list">
        {rows.map((e) => {
          // Declared order of the command's inputs, then any other key the trail kept.
          const declared = (meta?.commands[e.action]?.inputs ?? []).map((i) => i.name);
          const keys = Object.keys(e.inputs ?? {}).sort((a, b) => (declared.indexOf(a) + 1 || 99) - (declared.indexOf(b) + 1 || 99));
          const changed = e.from_state && e.to_state && e.from_state !== e.to_state;
          return (
            <li key={e.id} className="history-entry" data-action={e.action}>
              <p className="history-head">
                <strong>{actionLabel(ctx, meta, e.action)}</strong>
                <span className="meta">
                  {' · '}
                  <time dateTime={e.at}>{formatValue(e.at, 'datetime', ctx.locale, bothTimes(ctx.doc))}</time>
                  {' · '}
                  <span data-actor={e.by_me ? 'me' : e.cause}>{e.by_me ? ctx.s('history.by_me', 'You') : ctx.s(`history.cause.${e.cause}`, e.cause)}</span>
                </span>
              </p>
              {changed && (
                <p className="history-state" data-before={e.from_state ?? ''} data-after={e.to_state ?? ''}>
                  {interpolate(ctx.s('history.state', '{before} → {after}'), { before: stateLabel(meta, e.from_state), after: stateLabel(meta, e.to_state) })}
                </p>
              )}
              {keys.length > 0 && (
                <dl className="history-inputs">
                  {keys.map((k) => (
                    <div key={k} data-input={k}>
                      <dt>{(meta?.commands[e.action]?.inputs ?? []).find((i) => i.name === k)?.label ?? k}</dt>
                      <dd>{inputValue(meta, e.action, k, e.inputs![k], ctx.locale)}</dd>
                    </div>
                  ))}
                </dl>
              )}
              {shownChanges(e, meta).length > 0 && (
                <dl className="history-inputs">
                  {shownChanges(e, meta).map((c) => (
                    <div key={c.field} data-change={c.field}>
                      <dt>{labelOf(ctx.doc.strings, meta, c.field)}</dt>
                      <dd>{interpolate(ctx.s('history.state', '{before} → {after}'), { before: value(c, 'from'), after: value(c, 'to') })}</dd>
                    </div>
                  ))}
                </dl>
              )}
            </li>
          );
        })}
      </ol>
      {truncated && <p className="meta">{ctx.s('history.truncated', 'Older changes are not shown.')}</p>}
    </section>
  );
};
