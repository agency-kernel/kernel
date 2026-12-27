// `widget-card@1` on native (G-UIK-4): the header (overline, title as a level-2 heading, count, actions) and the
// list of rows, each a link when `link` is set; `variant: section` draws the header alone. An icon-only action
// shows its label.
import { View } from 'react-native';
import type { DocAction } from '@s4/schema';
import { evalArgs, formatValue, sectionCount } from '@s4/runtime';
import type { NodeProps } from '@s4/runtime/host';
import { BlockState, ErrorState, useMeta, useRecords } from '../../../../native/src/blocks/kit.tsx';
import { rowTexts } from './logic.ts';
import { ActionBtn, Icon, Link, Txt, useT } from '../../../../native/src/registry.tsx';

type Row = Record<string, unknown>;

function Count({ query, ctx }: { query: string; ctx: NodeProps['ctx'] }) {
  const n = sectionCount(useRecords({}, ctx, undefined, query).res);
  return n === undefined ? null : <Txt>{formatValue(n, 'integer', ctx.locale)}</Txt>;
}

function Rows({ node, ctx }: NodeProps) {
  const th = useT();
  const l = node.props.list;
  const meta = useMeta(ctx, l.query);
  const { res, loading, error } = useRecords({ query: l.query }, ctx);
  const rows = (res.rows as Row[]).slice(0, l.max ?? 5);
  // a failed read is said, with a retry, and loading is said: never the empty line (rev6 #59)
  if (error) return <ErrorState ctx={ctx} error={error} meta={meta} />;
  if (loading && !rows.length) return <BlockState kind="loading" ctx={ctx} />;
  if (!rows.length) return node.props.empty ? <Txt style={{ color: th.c('text.muted') }}>{node.props.empty}</Txt> : null;
  return (
    <View style={{ gap: th.space(2) }}>
      {rows.map((row, i) => {
        const t = rowTexts(row, l, meta, ctx.locale, ctx.doc);
        const body = (
          <View>
            <Txt style={{ fontWeight: '700' }}>{t.title}</Txt>
            {t.meta ? <Txt style={{ color: th.c('text.muted') }}>{t.meta}</Txt> : null}
          </View>
        );
        return (
          <View key={String(row.id ?? i)}>
            {l.link ? (
              <Link to={{ route: l.link.route, args: evalArgs(l.link.args, { ...ctx.scope, row }) }} ctx={ctx}>
                {body}
              </Link>
            ) : (
              body
            )}
          </View>
        );
      })}
    </View>
  );
}

export function NativeWidgetCard({ node, ctx }: NodeProps) {
  const p = node.props;
  const th = useT();
  const head = (
    <View style={{ gap: th.space(1) }}>
      {p.overline ? <Txt style={{ color: th.c('text.muted'), textTransform: th.t['font.overline.transform'] ?? 'uppercase' }}>{p.overline}</Txt> : null}
      <View style={{ flexDirection: 'row', alignItems: 'center', flexWrap: 'wrap', gap: th.space(2) }}>
        <View style={{ flexDirection: 'row', alignItems: 'center', flexShrink: 1, gap: th.space(2) }}>
          <Icon name={p.icon} />
          <Txt role="heading" level={2} style={{ fontWeight: '700', flexShrink: 1 }}>
            {p.title}
          </Txt>
        </View>
        {p.count ? <Count query={p.count.query} ctx={ctx} /> : null}
      </View>
      {node.actions.length > 0 && (
        <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(2) }}>
          {node.actions.map((a: DocAction, i: number) => (
            <ActionBtn key={i} a={a} ctx={ctx} />
          ))}
        </View>
      )}
    </View>
  );
  if (p.variant === 'section') return <View testID={`node-${node.id}`}>{head}</View>;
  return (
    <View testID={`node-${node.id}`} style={{ gap: th.space(3), padding: th.space(3), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius }}>
      {head}
      {p.list ? <Rows node={node} ctx={ctx} /> : null}
      {p.more ? (
        <Link to={{ route: p.more.route, args: evalArgs(p.more.args, ctx.scope) }} ctx={ctx}>
          <Txt>{p.more.label}</Txt>
        </Link>
      ) : null}
    </View>
  );
}
