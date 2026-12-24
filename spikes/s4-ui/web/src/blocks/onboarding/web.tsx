// `onboarding@1` on the web: a person's dossier, its status, then each step in the journey's order as done (with its
// date), to do or locked. Every label comes from the server in the reader's locale (ADR 032), the states' words from
// the platform strings: the block names no journey, step or status.
import { dossierSteps, completedCount, formatValue, interpolate, phaseKey } from '@s4/runtime';
import { useBinding, type NodeProps } from '@s4/runtime/host';
import { BlockState, ErrorState } from '../../block-state.tsx';
import './styles.css';

export const OnboardingBlock = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const { res, loading } = useBinding(p, ctx);
  const steps = dossierSteps(res.rows);
  const d = res.dossier;
  const id = `onboarding-${node.id}`;
  const { count, of } = completedCount(steps);
  return (
    <section className="block onboarding" data-node={node.id} aria-labelledby={`${id}-title`} aria-busy={loading || undefined}>
      <div className="onboarding-head">
        <h2 id={`${id}-title`}>{p.title ?? d?.label ?? ctx.s('onboarding.title', 'Onboarding')}</h2>
        {d && (
          <span className="onboarding-status" data-status={d.status}>
            {d.status_label ?? d.status}
          </span>
        )}
      </div>
      {res.error ? <ErrorState ctx={ctx} error={res.error} /> : loading && steps.length === 0 ? <BlockState kind="loading" ctx={ctx} /> : null}
      {!res.error && !loading && steps.length === 0 && <p>{ctx.s('onboarding.empty', 'No onboarding steps')}</p>}
      {steps.length > 0 && <p className="meta">{interpolate(ctx.s('onboarding.progress', '{count} of {of} steps completed'), { count: String(count), of: String(of) })}</p>}
      <ol className="onboarding-list">
        {steps.map((s) => (
          <li key={s.id} className="onboarding-item" data-step={s.id} data-state={s.state} aria-current={s.state === 'available' ? 'step' : undefined}>
            <span className="onboarding-label">{s.label ?? s.id}</span>
            <span className="onboarding-state">
              {s.state === 'completed' && s.done_on
                ? interpolate(ctx.s('onboarding.done_on', 'Completed on {date}'), { date: formatValue(s.done_on, 'date', ctx.locale) })
                : ctx.s(phaseKey(s.state), s.state)}
            </span>
          </li>
        ))}
      </ol>
    </section>
  );
};
