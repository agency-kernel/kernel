// `widget-card@1` on the web (G-UIK-4): a dashboard's framed widget, or (`variant: section`) its header alone as a
// section header. The header is a level-2 heading (icon, title, count) with the overline above it; the node's actions
// are icon buttons named by their labels. The list is a real list (`ul`), each row a link when `link` is set.
import type { DocAction } from '@s4/schema';
import { celBool, evalArgs, formatValue, sectionCount } from '@s4/runtime';
import { toHash, useBinding, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { Icon } from '../../icons.tsx';
import { ActionButton } from '../../registry.tsx';
import { BlockState, ErrorState } from '../../block-state.tsx';
import { useMeta } from '../../records-blocks.tsx';
import { rowTexts } from './logic.ts';
import './styles.css';

type Row = Record<string, unknown>;

/** A header action: an icon button named by its label when it has an icon, else the usual button. */
function HeadAction({ a, ctx }: { a: DocAction; ctx: RenderCtx }) {
  // G-PCL-25: the card draws an icon action itself, so it holds the action's `show_if` first (rev8 #210)
  if ('show_if' in a && a.show_if && !celBool(a.show_if, ctx.scope)) return null;
  const icon = (a as { icon?: string }).icon;
  const label = (a as { label?: string }).label ?? '';
  if (icon && a.kind === 'route')
    return (
      <a className="btn icon-btn" href={toHash(a.route, evalArgs(a.args, ctx.scope))} aria-label={label} title={label}>
        <Icon name={icon} />
      </a>
    );
  // k-list-refresh: reads the named blocks again, an icon button named by its label
  if (icon && a.kind === 'refresh')
    return (
      <button type="button" className="btn icon-btn" aria-label={label} title={label} data-refresh={a.nodes.join(' ')} onClick={() => ctx.run(a)}>
        <Icon name={icon} />
      </button>
    );
  if (icon && a.kind === 'command' && !a.confirm && !(a as { form?: unknown }).form) {
    const enabled = ctx.api.decide('command', a.command);
    return (
      <button type="button" className="btn icon-btn" aria-label={label} title={label} aria-disabled={enabled ? undefined : true} onClick={() => enabled && ctx.run(a)}>
        <Icon name={icon} />
      </button>
    );
  }
  return <ActionButton a={a} ctx={ctx} />;
}

function Count({ query, ctx }: { query: string; ctx: RenderCtx }) {
  const n = sectionCount(useBinding({}, ctx, undefined, query).res);
  return n === undefined ? null : <span className="badge widget-count">{formatValue(n, 'integer', ctx.locale)}</span>;
}

function Head({ node, ctx }: NodeProps) {
  const p = node.props;
  return (
    <div className="widget-head">
      <div className="widget-head-text">
        {p.overline ? <p className="widget-overline" id={`${node.id}-overline`}>{p.overline}</p> : null}
        <h2 className="widget-title" id={`${node.id}-title`}>
          {p.icon ? <span className="widget-icon"><Icon name={p.icon} /></span> : null}
          <span className="widget-title-text">{p.title}</span>
          {p.count ? <Count query={p.count.query} ctx={ctx} /> : null}
        </h2>
      </div>
      {node.actions.length > 0 && (
        <div className="widget-actions">
          {node.actions.map((a: DocAction, i: number) => (
            <HeadAction key={i} a={a} ctx={ctx} />
          ))}
        </div>
      )}
    </div>
  );
}

function Rows({ node, ctx }: NodeProps) {
  const l = node.props.list;
  const meta = useMeta(ctx, l.query);
  const { res, loading } = useBinding({ query: l.query }, ctx);
  const rows = (res.rows as Row[]).slice(0, l.max ?? 5);
  // a failed read is said, with a retry: never the empty line, which would read as nothing to do (rev6 #59)
  if (res.error) return <ErrorState ctx={ctx} error={res.error} meta={meta} />;
  if (loading && !rows.length) return <BlockState kind="loading" ctx={ctx} />;
  if (!rows.length) return node.props.empty ? <p className="meta widget-empty">{node.props.empty}</p> : null;
  return (
    <ul className="widget-list">
      {rows.map((row, i) => {
        const t = rowTexts(row, l, meta, ctx.locale, ctx.doc);
        const inner = (
          <>
            <span className="widget-row-title">{t.title}</span>
            {t.meta ? <span className="meta widget-row-meta">{t.meta}</span> : null}
          </>
        );
        return (
          <li key={String(row.id ?? i)} className="widget-row">
            {l.link ? (
              <a className="widget-row-link" href={toHash(l.link.route, evalArgs(l.link.args, { ...ctx.scope, row }))}>
                {inner}
              </a>
            ) : (
              inner
            )}
          </li>
        );
      })}
    </ul>
  );
}

export function WidgetCard({ node, ctx }: NodeProps) {
  const p = node.props;
  if (p.variant === 'section')
    return (
      <header className="widget-section" data-node={node.id}>
        <Head node={node} ctx={ctx} />
      </header>
    );
  return (
    <section className="block widget-card" data-node={node.id} aria-labelledby={`${node.id}-title`}>
      <Head node={node} ctx={ctx} />
      {/* a list the reader may not read is pruned: no empty line, which may be untrue (rev6 #59 NIT 3) */}
      {p.list ? <Rows node={node} ctx={ctx} /> : null}
      {p.more ? (
        <a className="widget-more" href={toHash(p.more.route, evalArgs(p.more.args, ctx.scope))}>
          {p.more.label}
        </a>
      ) : null}
    </section>
  );
}
