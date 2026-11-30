// `mode-switch@1` on the web: a labelled group of links, one per mode (an explicit route); the open one is marked
// `aria-current="page"`. Fewer than two options left after pruning: nothing.
import { toHash, type NodeProps } from '@s4/runtime/host';
import { Icon } from '../../icons.tsx';
import { isCurrent, optionArgs, shownOptions } from './logic.ts';

export function ModeSwitch({ node, ctx }: NodeProps) {
  const options = shownOptions(node.props.options);
  if (!options.length) return null;
  const params = (ctx.scope.params ?? {}) as Record<string, string>;
  return (
    <nav className="block mode-switch" aria-label={node.props.label} data-node={node.id}>
      {options.map((o) => {
        const args = optionArgs(o, ctx.scope);
        const current = isCurrent(o, ctx.doc.route, params, args);
        return (
          <a key={`${o.route}?${JSON.stringify(args)}`} className="mode-option" href={toHash(o.route, args)} aria-current={current ? 'page' : undefined}>
            {o.icon ? <Icon name={o.icon} /> : null}
            <span>{o.label}</span>
          </a>
        );
      })}
    </nav>
  );
}
