// `history@1` on native: the trail of one record (newest first) as the records API serves it, for any entity. Every
// label comes from the entity metadata (command, input, option and state labels) or the platform strings (plain
// writes, causes), as the web history block (web/src/history-block.tsx); the block names no entity, command or state.
import { View } from 'react-native';
import { bothTimes, changeFormat, changeText, formatValue, interpolate, namesNeeded, shownChanges, type EntityMeta, type FieldChange, type Row } from '@s4/runtime';
import { useRecordNames, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { display, formatOptions, labelOf } from './logic.ts';
import { BlockState, Card, ErrorState, H, Txt, useMeta, useRecords, useT, type Records } from '../kit.tsx';

type Entry = Row & { id: string; at: string; action: string; by_me: boolean; cause: string; from_state?: string | null; to_state?: string | null; inputs?: Record<string, string> | null; changes?: FieldChange[] };

const stateLabel = (meta: EntityMeta | null, s: string | null | undefined) => (s ? (meta?.states.find((x) => x.value === s)?.label ?? s) : '');

/** An input's value as the user chose it: an option by its label, a timestamp in the reader's locale and zone. */
export function inputValue(meta: EntityMeta | null, action: string, name: string, v: string, locale: string): string {
  const decl = (meta?.commands[action]?.inputs ?? []).find((i) => i.name === name);
  const opt = decl?.options.find((o) => o.value === v);
  if (opt) return opt.label;
  return formatValue(v, decl?.type === 'timestamp' ? 'datetime' : undefined, locale);
}

export function NativeHistory({ node, ctx }: NodeProps) {
  return <HistoryView node={node} ctx={ctx} meta={useMeta(ctx, node.props.query)} data={useRecords(node.props, ctx)} />;
}

export function HistoryView({ node, ctx, meta, data }: { node: any; ctx: RenderCtx; meta: EntityMeta | null; data: Records }) {
  const p = node.props;
  const th = useT();
  const rows = (data.res.rows as Entry[]).filter((e) => !p.actions || p.actions.includes(e.action));
  const names = useRecordNames(ctx.api, namesNeeded(rows, meta));
  const value = (c: FieldChange, side: 'from' | 'to') => changeText(meta, c, side, names, (f, v) => display(meta, f, v, changeFormat(f, meta), ctx.locale, formatOptions(ctx.doc)), ctx.s('history.unnamed', '(not shown)'));
  const truncated = (data.res.total ?? 0) > data.res.rows.length;
  const actionLabel = (a: string) => meta?.commands[a]?.label ?? ctx.s(`history.action.${a}`, a);
  let body;
  if (data.error) body = <ErrorState ctx={ctx} error={data.error} meta={meta} />;
  else if (data.loading && rows.length === 0) body = <BlockState kind="loading" ctx={ctx} />;
  else if (rows.length === 0) body = <BlockState kind="empty" ctx={ctx} text={ctx.s('history.empty', 'No changes yet')} />;
  else
    body = (
      <View role="list" style={{ gap: th.space(3) }}>
        {rows.map((e) => {
          const declared = (meta?.commands[e.action]?.inputs ?? []).map((i) => i.name);
          const keys = Object.keys(e.inputs ?? {}).sort((a, b) => (declared.indexOf(a) + 1 || 99) - (declared.indexOf(b) + 1 || 99));
          const changed = e.from_state && e.to_state && e.from_state !== e.to_state;
          return (
            <View key={e.id} role="listitem" testID={`entry-${e.id}`} style={{ gap: 2 }}>
              <Txt style={{ fontWeight: '700' }}>{actionLabel(e.action)}</Txt>
              <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>
                {`${formatValue(e.at, 'datetime', ctx.locale, bothTimes(ctx.doc))} · ${e.by_me ? ctx.s('history.by_me', 'You') : ctx.s(`history.cause.${e.cause}`, e.cause)}`}
              </Txt>
              {changed ? <Txt>{interpolate(ctx.s('history.state', '{before} → {after}'), { before: stateLabel(meta, e.from_state), after: stateLabel(meta, e.to_state) })}</Txt> : null}
              {keys.map((k) => (
                <Txt key={k} style={{ fontSize: th.small }}>{`${(meta?.commands[e.action]?.inputs ?? []).find((i) => i.name === k)?.label ?? k}: ${inputValue(meta, e.action, k, e.inputs![k], ctx.locale)}`}</Txt>
              ))}
              {shownChanges(e, meta).map((c) => (
                <Txt key={`change-${c.field}`} style={{ fontSize: th.small }}>{`${labelOf(ctx.doc.strings, meta, c.field)}: ${interpolate(ctx.s('history.state', '{before} → {after}'), { before: value(c, 'from'), after: value(c, 'to') })}`}</Txt>
              ))}
            </View>
          );
        })}
      </View>
    );
  return (
    <Card>
      <View role="region" aria-label={p.title ?? ctx.s('history.title', 'History')} aria-busy={data.loading || undefined} testID={`node-${node.id}`} style={{ gap: th.space(2) }}>
        {p.title ? <H level={2}>{p.title}</H> : null}
        {body}
        {truncated ? <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{ctx.s('history.truncated', 'Older changes are not shown.')}</Txt> : null}
      </View>
    </Card>
  );
}
