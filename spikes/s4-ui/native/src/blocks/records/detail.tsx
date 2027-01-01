// `detail@1` on the records API, native: one record read from the server, its title, its sections of labelled
// fields (a section may fold behind its heading: `collapsed`), and its actions (commands by the record's own flags,
// with the reason when one is not offered; routes as links). Loading and error states as every records block; a record
// that is gone or not readable shows the reason. Same props as the web block (schema/src/blocks/detail.ts).
import { useState } from 'react';
import { Image, View } from 'react-native';
import { avatarOf, detailSubtitle, evalArgs, fieldOf, fileOf, getPath, tenantDetail, toneValue, type EntityMeta, type RecordsApi, type Row } from '@s4/runtime';
import { usePicture, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { BlockState, Card, ErrorState, Formatted, H, Link, RowAction, RowActions, Section, shownFor, Txt, useMeta, useRecords, useT, type Records } from '../kit.tsx';
import { display, formatOptions, labelOf, zoneOf } from './logic.ts';
import { FileField } from './file-field.tsx';

export function NativeRecordsDetail({ node, ctx }: NodeProps) {
  return <DetailView node={node} ctx={ctx} meta={useMeta(ctx, node.props.query)} data={useRecords(node.props, ctx)} />;
}

export function DetailView({ node, ctx, meta: base, data }: { node: any; ctx: RenderCtx; meta: EntityMeta | null; data: Records }) {
  const th = useT();
  const row: Row | undefined = data.res.rows[0];
  const { p, meta } = tenantDetail(node.props, base, row);
  // k-person-picture: a file the reader just uploaded or removed here, so the header's picture follows it
  // (a field name to its value), kept for the record object as read: a record read again (another object) drops it
  const [files, setFiles] = useState<{ row: Row | undefined; values: Record<string, unknown> }>({ row: undefined, values: {} });
  if (data.error) return <Card><ErrorState ctx={ctx} error={data.error} meta={meta} /></Card>;
  if (data.loading && !row) return <Card><BlockState kind="loading" ctx={ctx} /></Card>;
  if (!row) return null;
  const v = (f: any) => {
    const name = fieldOf(f);
    const fmt = typeof f === 'string' ? undefined : f.format;
    const tones = typeof f === 'string' ? undefined : f.tones;
    return <Formatted v={row[name]} format={fmt} ctx={ctx} tones={tones} zone={zoneOf(p, row)} text={display(meta, name, row[name], fmt, ctx.locale, formatOptions(ctx.doc, tones, zoneOf(p, row)))} />;
  };
  const acts = (node.actions ?? []).filter((a: any) => shownFor(a, ctx, row)).map((a: any, i: number) =>
    a.kind === 'command' ? <RowAction key={i} a={a} ctx={ctx} row={row} meta={meta} /> : a.kind === 'route' ? <Link key={i} ctx={ctx} to={{ route: a.route, args: evalArgs(a.args, { ...ctx.scope, row }) }}>{a.label}</Link> : a.kind === 'link' ? <Link key={i} ctx={ctx} to={{ href: a.href }}>{a.label}</Link> : null,
  );
  // G-PCA-13: the header under the title, as on the web: subtitle fields joined, then the badges as pills
  const subtitle = detailSubtitle(p.subtitle, row, meta, (f, x, fmt) => display(meta, f, x, fmt, ctx.locale, formatOptions(ctx.doc, undefined, zoneOf(p, row))));
  const badges = (p.badges ?? []).filter((b: any) => row[b.field] != null).map((b: any) => (
    <Formatted key={b.field} v={row[b.field]} format="pill" ctx={ctx} tones={b.tone_map} text={display(meta, b.field, row[b.field], undefined, ctx.locale, formatOptions(ctx.doc, b.tone_map, zoneOf(p, row)))} />
  ));
  return (
    <Card style={{ gap: th.space(2) }}>
      <View testID={`node-${node.id}`} style={{ gap: th.space(2) }}>
        {p.picture || p.title ? (
          <View style={{ flexDirection: 'row', alignItems: 'center', gap: th.space(3) }}>
            {p.picture ? <Picture ctx={ctx} meta={meta} row={row} field={p.picture} value={localFile(files, row, p.picture)} name={p.title ? display(meta, fieldOf(p.title), row[fieldOf(p.title)], undefined, ctx.locale) : ''} /> : null}
            {p.title ? <H level={2}>{display(meta, fieldOf(p.title), row[fieldOf(p.title)], undefined, ctx.locale, formatOptions(ctx.doc))}</H> : null}
          </View>
        ) : null}
        {subtitle ? <Txt style={{ color: th.c('text.muted') }}>{subtitle}</Txt> : null}
        {badges.length > 0 ? <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1) }}>{badges}</View> : null}
        {(p.sections ?? []).map((s: any) => (
          <Section key={s.label} label={s.label} collapsed={s.collapsed}>
            <View style={{ gap: th.space(2) }}>
              {s.fields.map((f: any) => (
                <View key={fieldOf(f)} style={{ gap: 2 }}>
                  <Txt style={{ fontSize: th.small, color: th.c('text.muted') }}>{labelOf(ctx.doc.strings, meta, f)}</Txt>
                  {meta?.fields.find((m) => m.name === fieldOf(f))?.type === 'file' ? (
                    <FileField key={`${row.id}:${fileOf(getPath(row, fieldOf(f)))?.sha256 ?? ''}`} ctx={ctx} meta={meta} row={row} field={fieldOf(f)} changed={(x) => setFiles((o) => ({ row, values: { ...(o.row === row ? o.values : {}), [fieldOf(f)]: x } }))} />
                  ) : (
                    v(f)
                  )}
                </View>
              ))}
            </View>
          </Section>
        ))}
        {acts.length > 0 ? <RowActions>{acts}</RowActions> : null}
      </View>
    </Card>
  );
}

/** A record's picture before its title (k-person-picture), as on the web: the image of its picture field, read with the
 *  caller's token; without one, while it loads, or when its read is refused, the name's initials. Decoration only. */
function Picture({ ctx, meta, row, field, value, name }: { ctx: RenderCtx; meta: EntityMeta | null; row: Row; field: string; value: unknown; name: string }) {
  const th = useT();
  const src = usePicture(ctx.api as RecordsApi, meta?.entity ?? '', String(row.id), field, value);
  const size = th.space(7);
  // An image the page cannot draw (blocked, or no image after all) gives way to the initials too.
  const [broken, setBroken] = useState<string | null>(null);
  if (src && broken !== src)
    return <Image testID={`picture-${field}`} source={{ uri: src }} accessible={false} aria-hidden onError={() => setBroken(src)} style={{ width: size, height: size, borderRadius: size }} />;
  const a = avatarOf(name, ctx.locale);
  if (!a) return null;
  const color = toneValue(a.tone, th.t) ?? th.c('text.muted');
  return (
    <View testID={`initials-${field}`} accessible={false} aria-hidden style={{ width: size, height: size, borderRadius: size, alignItems: 'center', justifyContent: 'center', borderWidth: 1, borderColor: color }}>
      <Txt style={{ color, fontWeight: '600' }}>{a.initials}</Txt>
    </View>
  );
}

/** The picture field's value as the reader last set it here (k-person-picture), on the record as it was read then;
 *  once the block shows another record, or reads this one again, the record's own. */
function localFile(files: { row: Row | undefined; values: Record<string, unknown> }, row: Row, field: string): unknown {
  return files.row === row && field in files.values ? files.values[field] : getPath(row, field);
}
