// `page-header@1` on the web: a level-2 heading (the shell already shows the page title as h1), an optional icon
// and subtitle, and the page's main actions.
import type { DocAction } from '@s4/schema';
import { headerTitle } from '@s4/runtime';
import { useBinding, type NodeProps } from '@s4/runtime/host';
import { Icon } from '../../icons.tsx';
import { ActionButton } from '../../registry.tsx';

export function PageHeader({ node, ctx }: NodeProps) {
  const p = node.props;
  // G40: the title's placeholders read the bound row (none bound: the title as written)
  const row = useBinding(p.title_from ?? {}, ctx).res.rows[0];
  return (
    <header className="block page-header" data-node={node.id}>
      <div className="page-header-text">
        <h2>
          {p.icon ? <Icon name={p.icon} /> : null}
          <span>{headerTitle(p, row)}</span>
        </h2>
        {p.subtitle ? <p className="meta">{p.subtitle}</p> : null}
      </div>
      {node.actions.length > 0 && (
        <div className="row-actions">
          {node.actions.map((a: DocAction, i: number) => (
            <ActionButton key={i} a={a} ctx={ctx} />
          ))}
        </div>
      )}
    </header>
  );
}
