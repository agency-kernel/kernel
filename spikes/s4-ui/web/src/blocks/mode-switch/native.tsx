// `mode-switch@1` on native: a labelled row of links, one per mode; the current one is shown bold in the brand colour.
// On the mode's own route it is plain text; on another page of that mode (G-PCC-PW11) it stays a link to the mode's
// route. Fewer than two options left after pruning: nothing.
import { Fragment, useEffect } from 'react';
import { View } from 'react-native';
import type { NodeProps } from '@s4/runtime/host';
import { Link, Txt, useT, WithIcon } from '../../../../native/src/registry.tsx';
import { currentMode, isCurrent, keepMode, lastMode, optionArgs, shownOptions } from './logic.ts';

export function NativeModeSwitch({ node, ctx }: NodeProps) {
  const th = useT();
  const options = shownOptions(node.props.options);
  const params = (ctx.scope.params ?? {}) as Record<string, string>;
  const items = [...(ctx.doc.nav?.items ?? []), ...(ctx.doc.nav?.more ?? [])];
  const mode = currentMode(options, ctx.doc.route, params, (o) => optionArgs(o, ctx.scope), items, lastMode(node.id));
  const fixedId = mode.fixed ? options[mode.index]?.id : undefined;
  useEffect(() => keepMode(node.id, fixedId), [node.id, fixedId]);
  if (!options.length) return null;
  return (
    <View role="navigation" aria-label={node.props.label} testID={`node-${node.id}`} style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(3) }}>
      {options.map((o) => {
        const args = optionArgs(o, ctx.scope);
        const current = options.indexOf(o) === mode.index;
        const key = `${o.route}?${JSON.stringify(args)}`;
        const link = <Link ctx={ctx} to={{ route: o.route, args }}>{o.label}</Link>;
        const own = current && isCurrent(o, ctx.doc.route, params, args);
        const drawn = current ? <Txt style={{ fontWeight: '700', color: th.c('brand.text') }}>{own ? o.label : link}</Txt> : link;
        return o.icon ? <WithIcon key={key} name={o.icon} color={th.c(own ? 'brand.text' : 'brand.primary')}>{drawn}</WithIcon> : <Fragment key={key}>{drawn}</Fragment>;
      })}
    </View>
  );
}
