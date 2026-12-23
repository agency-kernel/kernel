// `mode-switch@1` on the web: a labelled group of links, one per mode (an explicit route); the open one is marked
// current: `aria-current="page"` on the mode's own route, `"true"` on another page of that mode (G-PCC-PW11,
// `currentMode`), where the link still opens the mode's own route.
// Fewer than two options left after pruning: nothing.
import { toHash, type NodeProps } from '@s4/runtime/host';
import { Icon } from '../../icons.tsx';
import { useEffect } from 'react';
import { currentMode, isCurrent, keepMode, lastMode, optionArgs, shownOptions } from './logic.ts';

export function ModeSwitch({ node, ctx }: NodeProps) {
  const options = shownOptions(node.props.options);
  const params = (ctx.scope.params ?? {}) as Record<string, string>;
  const items = [...(ctx.doc.nav?.items ?? []), ...(ctx.doc.nav?.more ?? [])];
  const mode = currentMode(options, ctx.doc.route, params, (o) => optionArgs(o, ctx.scope), items, lastMode(node.id));
  const fixedId = mode.fixed ? options[mode.index]?.id : undefined;
  useEffect(() => keepMode(node.id, fixedId), [node.id, fixedId]);
  if (!options.length) return null;
  return (
    <nav className="block mode-switch" aria-label={node.props.label} data-node={node.id}>
      {options.map((o) => {
        const args = optionArgs(o, ctx.scope);
        const current = options.indexOf(o) === mode.index;
        const own = isCurrent(o, ctx.doc.route, params, args);
        return (
          <a key={`${o.route}?${JSON.stringify(args)}`} className="mode-option" href={toHash(o.route, args)} aria-current={current ? (own ? 'page' : 'true') : undefined}>
            {o.icon ? <Icon name={o.icon} /> : null}
            <span>{o.label}</span>
          </a>
        );
      })}
    </nav>
  );
}
