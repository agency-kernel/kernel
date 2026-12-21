// `tile@1` on the records API, native: one figure read from the server (a count or a total), its label, an optional
// caption and a tone accent (the tile's tone; the web records tile uses no threshold either), and the route it opens.
// Same props as the web block (schema/src/blocks/tile.ts). Native draws no icon yet (native/src/registry.tsx `Icon`).
import { View } from 'react-native';
import { evalArgs, formatValue, tableFilter, toneValue, type EntityMeta, type Row } from '@s4/runtime';
import { bindingQuery, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { BlockState, ErrorState, Link, Txt, useMeta, useRecords, useT, type Records } from '../kit.tsx';
import { formatOptions, tileTone } from './logic.ts';

export function NativeRecordsTile({ node, ctx }: NodeProps) {
  // a filter bar or panel over this tile (G7: a count over the period the reader picks) narrows its count, as on the web
  const filter = tableFilter(ctx.state, node.id);
  return <TileView node={node} ctx={ctx} meta={useMeta(ctx, bindingQuery(node.props, ctx))} data={useRecords(node.props, ctx, filter ? { filter } : undefined)} />;
}

export function TileView({ node, ctx, data, meta }: { node: any; ctx: RenderCtx; data: Records; meta?: EntityMeta | null }) {
  const p = node.props;
  const th = useT();
  const row: Row | undefined = data.res.rows[0];
  const value = row ? row[p.value] : undefined;
  const tone = tileTone('neutral', p.tone);
  const text = row ? formatValue(value, p.format ?? 'integer', ctx.locale, formatOptions(ctx.doc)) : '…';
  const figure = <Txt style={{ fontSize: th.title * 1.3, fontWeight: '700', fontFamily: th.figure }}>{text}</Txt>;
  // G-PCL-9: the label above the value when the theme says so (reading order follows the drawing order)
  const labelFirst = th.t['tile.label.placement'] === 'before';
  const body = (
    <View style={{ gap: th.space(1) }}>
      {labelFirst ? null : figure}
      {p.route ? (
        <Link ctx={ctx} to={{ route: p.route.route, args: evalArgs(p.route.args, ctx.scope) }}>
          {p.label}
        </Link>
      ) : (
        <Txt>{p.label}</Txt>
      )}
      {labelFirst ? figure : null}
      {p.caption ? <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{p.caption}</Txt> : null}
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
