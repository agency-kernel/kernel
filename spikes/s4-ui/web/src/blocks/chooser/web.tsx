// `chooser@1` on the web: the options as a list of large targets (icon in its tone, label, description); a route
// or a call's form is a link, a command a button. An unknown icon draws nothing, an unknown tone is neutral.
import { evalArgs, toneCssVar, toneOf } from '@s4/runtime';
import { toHash, type NodeProps } from '@s4/runtime/host';
import { Icon } from '../../icons.tsx';
import { actionOf, shownOptions, type ChooserOption } from './logic.ts';
import './styles.css';

function Body({ o }: { o: ChooserOption }) {
  return (
    <>
      {o.icon && (
        <span className="chooser-icon" style={{ color: toneCssVar(toneOf(o.tone)) }}>
          <Icon name={o.icon} />
        </span>
      )}
      <span className="chooser-text">
        <span className="chooser-label">{o.label}</span>
        {o.description && <span className="chooser-desc">{o.description}</span>}
      </span>
    </>
  );
}

export function Chooser({ node, ctx }: NodeProps) {
  const p = node.props;
  const options = shownOptions(p.options);
  if (!options.length) return null;
  const title: string = p.title ?? ctx.s('chooser.title', 'Create');
  const cols = Number.isInteger(p.columns) ? Math.min(Math.max(p.columns, 1), 4) : 2;
  return (
    <section className="block chooser" data-node={node.id} aria-label={title}>
      <h2>{title}</h2>
      {p.intro && <p className="chooser-intro">{p.intro}</p>}
      <ul className="chooser-options" style={{ ['--chooser-columns' as any]: cols }}>
        {options.map((o) => {
          const a = actionOf(o);
          return (
            <li key={o.id}>
              {a.kind === 'route' ? (
                <a className="chooser-option" data-option={o.id} href={toHash(a.route, evalArgs(a.args, ctx.scope))}>
                  <Body o={o} />
                </a>
              ) : (
                <button type="button" className="chooser-option" data-option={o.id} onClick={() => ctx.run(a)}>
                  <Body o={o} />
                </button>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
