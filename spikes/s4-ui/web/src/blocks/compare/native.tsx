// `compare@1` on native: a phone has no room for columns, so each field is listed with its value in every record, in
// the list's order, under the record's heading.
import { View } from 'react-native';
import { countText, fieldOf, type EntityMeta, type Row } from '@s4/runtime';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import { BlockState, Card, ErrorState, Formatted, H, Txt, useMeta, useRecords, useT, type Records } from '../../../../native/src/blocks/kit.tsx';
import { display, formatOptions, labelOf } from '../../../../native/src/blocks/records/logic.ts';
import { compareArgs, leftOut } from './logic.ts';

export function NativeCompare({ node, ctx }: NodeProps) {
  return <CompareView node={node} ctx={ctx} meta={useMeta(ctx, node.props.query)} data={useRecords(node.props, ctx, compareArgs(node.props))} />;
}

export function CompareView({ node, ctx, meta, data }: { node: any; ctx: RenderCtx; meta: EntityMeta | null; data: Records }) {
  const p = node.props;
  const th = useT();
  const rows = data.res.rows as Row[];
  const text = (r: Row, f: any) => display(meta, fieldOf(f), r[fieldOf(f)], typeof f === 'string' ? undefined : f.format, ctx.locale, formatOptions(ctx.doc, f?.tone_map));
  const small = { fontSize: th.small, color: th.c('text.muted') };
  const more = leftOut(data.res);
  return (
    <Card style={{ gap: th.space(3) }}>
      <View testID={`node-${node.id}`} style={{ gap: th.space(3) }}>
        {p.title ? <H level={2}>{p.title}</H> : null}
        {data.error ? <ErrorState ctx={ctx} error={data.error} meta={meta} /> : null}
        {!data.error && rows.length === 0 ? <BlockState kind={data.loading ? 'loading' : 'empty'} ctx={ctx} text={data.loading ? undefined : p.empty?.label} /> : null}
        {!data.error && rows.length > 0
          ? p.sections.map((s: any, i: number) => (
              <View key={i} style={{ gap: th.space(2) }}>
                {s.label ? <H level={3}>{s.label}</H> : null}
                {s.fields.map((f: any) => (
                  <View key={fieldOf(f)} style={{ gap: th.space(1) }}>
                    <Txt style={{ fontWeight: '600' }}>{labelOf(ctx.doc.strings, meta, f)}</Txt>
                    {rows.map((r) => (
                      <View key={String(r.id)} style={{ gap: th.space(1) }}>
                        <Txt style={small}>{[p.heading, p.subheading].filter(Boolean).map((h) => text(r, h)).join(' · ')}</Txt>
                        <Formatted v={r[fieldOf(f)]} format={typeof f === 'string' ? undefined : f.format} ctx={ctx} tones={f?.tone_map} text={text(r, f)} />
                      </View>
                    ))}
                  </View>
                ))}
              </View>
            ))
          : null}
        {!data.error && more > 0 ? <Txt style={small}>{countText(ctx, 'compare.left_out', more, '{n} more not shown')}</Txt> : null}
      </View>
    </Card>
  );
}
