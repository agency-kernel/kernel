// `onboarding@1` on native: a person's dossier, its status, then each step as done (with its date), to do or locked,
// as the web block (web/src/blocks/onboarding/web.tsx). Every label comes from the server in the reader's locale
// (ADR 032), the states' words from the platform strings: the block names no journey, step or status.
import { View } from 'react-native';
import { dossierSteps, completedCount, formatValue, interpolate, phaseKey } from '@s4/runtime';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import { BlockState, Card, ErrorState, H, Txt, useRecords, useT, type Records } from '../kit.tsx';

export function NativeOnboarding({ node, ctx }: NodeProps) {
  return <OnboardingView node={node} ctx={ctx} data={useRecords(node.props, ctx)} />;
}

export function OnboardingView({ node, ctx, data }: { node: any; ctx: RenderCtx; data: Records }) {
  const p = node.props;
  const th = useT();
  const steps = dossierSteps(data.res.rows);
  const d = data.res.dossier;
  const { count, of } = completedCount(steps);
  let body;
  if (data.error) body = <ErrorState ctx={ctx} error={data.error} />;
  else if (data.loading && steps.length === 0) body = <BlockState kind="loading" ctx={ctx} />;
  else if (steps.length === 0) body = <BlockState kind="empty" ctx={ctx} text={ctx.s('onboarding.empty', 'No onboarding steps')} />;
  else
    body = (
      <View style={{ gap: th.space(2) }}>
        <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{interpolate(ctx.s('onboarding.progress', '{count} of {of} steps completed'), { count: String(count), of: String(of) })}</Txt>
        <View role="list" style={{ gap: th.space(2) }}>
          {steps.map((s) => (
            <View key={s.id} role="listitem" testID={`step-${s.id}`} aria-current={s.state === 'available' ? 'step' : undefined} style={{ flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'space-between', gap: th.space(2) }}>
              <Txt style={{ fontWeight: s.state === 'available' ? '700' : '400', color: s.state === 'locked' ? th.c('text.muted') : undefined }}>{s.label ?? s.id}</Txt>
              <Txt style={{ fontSize: th.small, color: s.state === 'locked' ? th.c('text.muted') : undefined }}>
                {s.state === 'completed' && s.done_on
                  ? interpolate(ctx.s('onboarding.done_on', 'Completed on {date}'), { date: formatValue(s.done_on, 'date', ctx.locale) })
                  : ctx.s(phaseKey(s.state), s.state)}
              </Txt>
            </View>
          ))}
        </View>
      </View>
    );
  return (
    <Card>
      <View role="region" aria-label={p.title ?? d?.label ?? ctx.s('onboarding.title', 'Onboarding')} aria-busy={data.loading || undefined} testID={`node-${node.id}`} style={{ gap: th.space(2) }}>
        <View style={{ flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'space-between', gap: th.space(2) }}>
          <H level={2}>{p.title ?? d?.label ?? ctx.s('onboarding.title', 'Onboarding')}</H>
          {d ? (
            <View testID="onboarding-status">
              <Txt style={{ fontSize: th.small }}>{d.status_label ?? d.status}</Txt>
            </View>
          ) : null}
        </View>
        {body}
      </View>
    </Card>
  );
}
