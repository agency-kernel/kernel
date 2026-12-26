// `timeframe@1` on the web: one segmented row; a choice goes to the address under the node's id (the runtime turns it
// into each target's term), so a link, back and reload keep the period.
import type { NodeProps } from '@s4/runtime/host';
import { timeframeChoice, timeframeKey } from '@s4/runtime';
import { Segmented } from '../segmented/web.tsx';
import { choiceOptions } from './logic.ts';
import './styles.css';

export function Timeframe({ node, ctx }: NodeProps) {
  const p = node.props;
  const params = (ctx.scope.params ?? {}) as Record<string, string>;
  const label = p.label ?? ctx.s('timeframe.label', 'Timeframe');
  return (
    <section className="block timeframe" data-node={node.id} aria-label={label}>
      <Segmented id={`${node.id}-timeframe`} label={label} options={choiceOptions(ctx, p.spans)} value={timeframeKey(timeframeChoice(p, node.id, params))} onChange={(v) => v && ctx.navigate(ctx.doc.route, { ...params, [node.id]: v })} />
    </section>
  );
}
