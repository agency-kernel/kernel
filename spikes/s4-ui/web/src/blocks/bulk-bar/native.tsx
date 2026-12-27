// `bulk-bar@1` on native: the same count, actions (with their confirmation and what they ask) and outcome, as
// pressables and text: a listed value is one pressable per option, any other a text box.
import { useState } from 'react';
import { Pressable, View } from 'react-native';
import { Text, TextInput } from '../../../../native/src/text.tsx';
import { countText, interpolate } from '@s4/runtime';
import { useHoldPopups, type NodeProps } from '@s4/runtime/host';
import { useT } from '../../../../native/src/registry.tsx';
import { RefPicker } from '../../../../native/src/blocks/records/inputs.tsx';
import { useBulkBar } from './hooks.ts';

export function NativeBulkBar({ node, ctx }: NodeProps) {
  const th = useT();
  const b = useBulkBar(node, ctx);
  const [asking, setAsking] = useState<any>(null);
  const [answers, setAnswers] = useState<Record<string, unknown>>({});
  const [picked, setPicked] = useState<Record<string, string>>({});
  useHoldPopups(Object.keys(answers).length > 0); // ADR 036
  const close = () => (setAsking(null), setAnswers({}), setPicked({}));
  const asked = asking ? b.asks(asking) : [];
  const ready = asked.every((x) => !x.required || (answers[x.field] !== undefined && answers[x.field] !== ''));
  const put = (f: string, v: unknown) => setAnswers((cur) => ({ ...cur, [f]: v }));
  if (!b.entity || (!b.ids.length && !b.result)) return null;
  const t = { color: th.c('text.default'), fontSize: th.font, fontFamily: th.family };
  const btn = (key: string, label: string, onPress: () => void) => (
    <Pressable key={key} role="button" disabled={!!b.busy} onPress={onPress} style={{ minHeight: th.control, minWidth: 44, paddingHorizontal: 14, justifyContent: 'center', borderRadius: th.radius, borderWidth: 1, borderColor: th.c('surface.border'), backgroundColor: th.c('surface.base') }}>
      <Text style={t}>{label}</Text>
    </Pressable>
  );
  const s = b.summary;
  return (
    <View role="region" aria-label={ctx.s('bulk.title', 'Selected rows')} style={{ flexDirection: 'row', flexWrap: 'wrap', alignItems: 'center', gap: th.space(2) }}>
      {b.ids.length ? <Text role="status" style={{ ...t, fontWeight: '600' }}>{countText(ctx, 'bulk.selected', b.ids.length, '{n} selected')}</Text> : null}
      {b.ids.length && !b.tooMany
        ? asking
          ? [
              asking.confirm ? <Text key="q" style={t}>{asking.confirm}</Text> : null,
              ...asked.map((x) => (
                <View key={x.field} style={{ gap: th.space(1) }}>
                  <Text style={t}>{x.label}</Text>
                  {x.picker ? (
                    <RefPicker m={x.m} f={{ field: x.field, picker: x.picker }} id={`ask-${x.field}`} ctx={ctx} value={answers[x.field]} label={x.label} shown={picked[x.field]} set={(v, l) => (put(x.field, v ?? undefined), l !== undefined && setPicked((cur) => ({ ...cur, [x.field]: l })))} />
                  ) : x.options.length ? (
                    <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1) }}>
                      {x.options.map((o) => btn(`${x.field}:${o.value}`, (answers[x.field] === o.value ? '✓ ' : '') + o.label, () => put(x.field, o.value)))}
                    </View>
                  ) : (
                    <TextInput aria-label={x.label} multiline={!!x.multiline} numberOfLines={x.multiline ? 3 : undefined} value={String(answers[x.field] ?? '')} onChangeText={(v) => put(x.field, v || undefined)} style={{ ...t, minHeight: th.control, borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, paddingHorizontal: 8 }} />
                  )}
                </View>
              )),
              ready ? btn('y', b.labelOf(asking), () => (b.run(asking, answers), close())) : null,
              btn('n', ctx.s('bulk.back', 'Back'), close),
            ]
          : (node.props.actions ?? []).map((a: any) => btn(b.keyOf(a), b.labelOf(a), () => (a.confirm || a.ask ? setAsking(a) : b.run(a))))
        : null}
      {b.result?.error ? <Text role="alert" style={t}>{b.result.error}</Text> : null}
      {s && s.pending === 0 ? (
        <View role="status" style={{ flexBasis: '100%', gap: th.space(1) }}>
          <Text style={t}>{interpolate(ctx.s('bulk.summary', '{ok} succeeded, {refused} refused'), { ok: String(s.ok), refused: String(s.refused.length) })}</Text>
          {s.refused.map((r) => (
            <Text key={r.id} style={{ ...t, color: th.c('status.danger') }}>
              {b.reason(r.code, r.params)}
            </Text>
          ))}
        </View>
      ) : null}
    </View>
  );
}
