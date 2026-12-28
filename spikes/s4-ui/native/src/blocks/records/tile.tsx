// `tile@1` on the records API, native: one figure read from the server (a count or a total), its label, an optional
// caption and a tone accent (the tile's tone; the web records tile uses no threshold either), and the route it opens.
// Same props as the web block (schema/src/blocks/tile.ts).
import { View } from 'react-native';
import { captionText, evalArgs, formatValue, previousFilter, tableFilter, toneValue, trend, type EntityMeta, type Row } from '@s4/runtime';
import { trendText } from '../../../../web/src/blocks/timeframe/logic.ts';
import { bindingQuery, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { BlockState, ErrorState, Link, TileIcon, Txt, useMeta, useRecords, useT, type Records } from '../kit.tsx';
import { formatOptions, tileTone } from './logic.ts';

export function NativeRecordsTile({ node, ctx }: NodeProps) {
  // a filter bar or panel over this tile (G7: a count over the period the reader picks) narrows its count, as on the web
  const filter = tableFilter(ctx.state, node.id);
  // f-stats-period: `compare: previous` also counts the period before, as on the web
  const prevFilter = node.props.compare === 'previous' ? previousFilter(ctx.state, node.id) : null;
  const prev = useRecords(prevFilter ? node.props : { ...node.props, query: undefined }, ctx, prevFilter ? { filter: prevFilter } : undefined);
  const meta = useMeta(ctx, bindingQuery(node.props, ctx));
  const data = useRecords(node.props, ctx, filter ? { filter } : undefined);
  // the change only once both counts are of the chosen period, as on the web (rev8 #528)
  const before = prevFilter && !data.loading && !prev.loading && !prev.res.error ? prev.res.rows[0] : undefined;
  return <TileView node={node} ctx={ctx} meta={meta} data={data} before={before} />;
}

export function TileView({ node, ctx, data, meta, before }: { node: any; ctx: RenderCtx; data: Records; meta?: EntityMeta | null; before?: Row }) {
  const p = node.props;
  const th = useT();
  const row: Row | undefined = data.res.rows[0];
  const value = row ? row[p.value] : undefined;
  const change = before ? trend(value, before[p.value]) : null;
  const tone = tileTone('neutral', p.tone);
  const caption = captionText(p, row, ctx.locale, formatOptions(ctx.doc));
  const text = row ? formatValue(value, p.format ?? 'number', ctx.locale, formatOptions(ctx.doc)) : '…';
  const figure = <Txt style={{ fontSize: th.title * 1.3, fontWeight: '700', fontFamily: th.figure }}>{text}</Txt>;
  // G-PCL-9: the label above the value when the theme says so (reading order follows the drawing order)
  const labelFirst = th.t['tile.label.placement'] === 'before';
  const body = (
    <View style={{ gap: th.space(1) }}>
      <TileIcon name={p.icon} />
      {labelFirst ? null : figure}
      {p.route ? (
        <Link ctx={ctx} to={{ route: p.route.route, args: evalArgs(p.route.args, ctx.scope) }}>
          {p.label}
        </Link>
      ) : (
        <Txt>{p.label}</Txt>
      )}
      {labelFirst ? figure : null}
      {change ? <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{trendText(ctx, change)}</Txt> : null}
      {caption ? <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{caption}</Txt> : null}
    </View>
  );
  return (
    <View
      role="region"
      aria-label={p.label}
      aria-busy={data.loading || undefined}
      testID={`node-${node.id}`}
      style={{
        backgroundColor: th.c('surface.raised'),
        borderWidth: 1,
        borderColor: th.c('surface.border'),
        borderRadius: th.radius,
        padding: th.space(4),
        ...(tone === 'neutral' ? {} : { borderLeftWidth: 4, borderLeftColor: toneValue(tone as any, th.t) }),
      }}
    >
      {data.error ? <ErrorState ctx={ctx} error={data.error} meta={meta} /> : data.loading && !row ? <BlockState kind="loading" ctx={ctx} /> : body}
    </View>
  );
}
