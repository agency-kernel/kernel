// `bulk-bar@1` on native: the same count, actions (with their confirmation) and outcome, as pressables and text.
import { useState } from 'react';
import { Pressable, Text, View } from 'react-native';
import { interpolate } from '@s4/runtime';
import type { NodeProps } from '@s4/runtime/host';
import { useT } from '../../../../native/src/registry.tsx';
import { useBulkBar } from './hooks.ts';

export function NativeBulkBar({ node, ctx }: NodeProps) {
  const th = useT();
  const b = useBulkBar(node, ctx);
  const [asking, setAsking] = useState<any>(null);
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
      {b.ids.length ? <Text role="status" style={{ ...t, fontWeight: '600' }}>{interpolate(ctx.s('bulk.selected', '{n} selected'), { n: String(b.ids.length) })}</Text> : null}
      {b.ids.length && !b.tooMany
        ? asking
          ? [<Text key="q" style={t}>{asking.confirm}</Text>, btn('y', b.labelOf(asking), () => (setAsking(null), b.run(asking))), btn('n', ctx.s('bulk.back', 'Back'), () => setAsking(null))]
          : (node.props.actions ?? []).map((a: any) => btn(a.command, b.labelOf(a), () => (a.confirm ? setAsking(a) : b.run(a))))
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
