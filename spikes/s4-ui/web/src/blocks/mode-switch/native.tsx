// `mode-switch@1` on native: a labelled row of links, one per mode; the open one is marked current and shown in the
// brand colour. Fewer than two options left after pruning: nothing.
import { View } from 'react-native';
import type { NodeProps } from '@s4/runtime/host';
import { Link, Txt, useT } from '../../../../native/src/registry.tsx';
import { isCurrent, optionArgs, shownOptions } from './logic.ts';

export function NativeModeSwitch({ node, ctx }: NodeProps) {
  const th = useT();
  const options = shownOptions(node.props.options);
  if (!options.length) return null;
  const params = (ctx.scope.params ?? {}) as Record<string, string>;
  return (
    <View role="navigation" aria-label={node.props.label} testID={`node-${node.id}`} style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(3) }}>
      {options.map((o) => {
        const args = optionArgs(o, ctx.scope);
        const current = isCurrent(o, ctx.doc.route, params, args);
        return current ? (
          <Txt key={`${o.route}?${JSON.stringify(args)}`} style={{ fontWeight: '700', color: th.c('brand.text') }}>
            {o.label}
          </Txt>
        ) : (
          <Link key={`${o.route}?${JSON.stringify(args)}`} ctx={ctx} to={{ route: o.route, args }}>
            {o.label}
          </Link>
        );
      })}
    </View>
  );
}
