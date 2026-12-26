// `timeframe@1` on native: the same segmented row and the same address key as on the web.
import { View } from 'react-native';
import type { NodeProps } from '@s4/runtime/host';
import { timeframeChoice, timeframeKey } from '@s4/runtime';
import { NativeSegmented } from '../segmented/native.tsx';
import { choiceOptions } from './logic.ts';

export function NativeTimeframe({ node, ctx }: NodeProps) {
  const p = node.props;
  const params = (ctx.scope.params ?? {}) as Record<string, string>;
  return (
    <View testID={`timeframe-${node.id}`}>
      <NativeSegmented label={p.label ?? ctx.s('timeframe.label', 'Timeframe')} options={choiceOptions(ctx, p.spans)} value={timeframeKey(timeframeChoice(p, node.id, params))} onChange={(v) => v && ctx.navigate(ctx.doc.route, { ...params, [node.id]: v })} />
    </View>
  );
}
