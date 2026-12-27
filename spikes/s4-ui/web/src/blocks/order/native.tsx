// `order@1` on native: the same ordered list, phone-first. No drag: each row has "move up" and "move down" buttons
// when the reader may reorder (the same moves and writes as the web handles). The highlighted row is marked.
import { useState } from 'react';
import { Pressable, View } from 'react-native';
import { Text } from '../../../../native/src/text.tsx';
import type { NodeProps } from '@s4/runtime/host';
import { useT } from '../../../../native/src/registry.tsx';
import { useOrder } from './hooks.ts';

export function NativeOrder({ node, ctx }: NodeProps) {
  const th = useT();
  const o = useOrder(node, ctx);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  if (!o.ok) return null;
  const title: string = node.props.title ?? ctx.s('order.title', 'Order');
  const n = o.items.length;
  const run = async (from: number, to: number) => {
    setBusy(true);
    const e = await o.moveTo(from, to);
    setBusy(false);
    setError(e ?? '');
  };
  const btn = (glyph: string, label: string, on: boolean, press: () => void) => (
    <Pressable
      role="button"
      aria-label={label}
      disabled={!on || busy}
      onPress={press}
      style={{ minHeight: th.control, minWidth: 44, alignItems: 'center', justifyContent: 'center', borderRadius: th.radius, borderWidth: 1, borderColor: th.c('surface.border'), opacity: on ? 1 : 0.4 }}
    >
      <Text aria-hidden style={{ color: th.c('text.default'), fontSize: th.font }}>
        {glyph}
      </Text>
    </Pressable>
  );
  return (
    <View role="region" aria-label={title} style={{ gap: th.space(3), padding: th.space(4), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, backgroundColor: th.c('surface.raised') }}>
      <Text role="heading" aria-level={2} style={{ color: th.c('text.default'), fontSize: th.font * 1.1, fontWeight: '700', fontFamily: th.family }}>
        {title}
      </Text>
      <View role="list" style={{ gap: th.space(1) }}>
        {o.items.map((it, k) => {
          const isNew = !!o.highlight && it.id === o.highlight;
          return (
            <View
              role="listitem"
              key={it.id}
              style={{ flexDirection: 'row', alignItems: 'center', gap: th.space(2), minHeight: th.control, paddingHorizontal: th.space(2), borderWidth: 1, borderRadius: th.radius, borderColor: isNew ? th.c('brand.primary') : th.c('surface.border'), backgroundColor: th.c('surface.base') }}
            >
              <Text style={{ flex: 1, color: th.c('text.default'), fontSize: th.font, fontFamily: th.family }}>{it.label}</Text>
              {isNew ? <Text style={{ color: th.c('brand.primary'), fontSize: th.small, fontWeight: '700' }}>{ctx.s('order.new', 'New')}</Text> : null}
              {o.canMove ? btn('↑', `${ctx.s('order.up', 'Up')} ${it.label}`, k > 0, () => run(k, k - 1)) : null}
              {o.canMove ? btn('↓', `${ctx.s('order.down', 'Down')} ${it.label}`, k < n - 1, () => run(k, k + 1)) : null}
            </View>
          );
        })}
      </View>
      {error ? <Text role="alert">{error}</Text> : null}
    </View>
  );
}
