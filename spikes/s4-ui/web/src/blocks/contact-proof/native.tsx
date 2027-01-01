// `contact-proof@1` on native: the reader's own contact, whether it is checked, and the steps to check it with a code,
// as the web block (web.tsx): the same hook, the same refusals and wait.
import { View } from 'react-native';
import { interpolate, type EntityMeta } from '@s4/runtime';
import { useHoldPopups, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { BlockState, Btn, Card, ErrorState, H, Txt, useMeta, useRecords, useT, type Records } from '../../../../native/src/blocks/kit.tsx';
import { Box } from '../../../../native/src/blocks/records/inputs.tsx';
import { labelOf } from '../../../../native/src/blocks/records/logic.ts';
import { useContactProof, type Proof } from './hooks.ts';
import { checkable, holdsPopups, ownOf, provedOf } from './logic.ts';

export function NativeContactProof({ node, ctx }: NodeProps) {
  const p = node.props;
  const data = useRecords(p, ctx);
  const row = data.res.rows[0] as Record<string, unknown> | undefined;
  const proof = useContactProof(ctx, (ctx.api as any)?.queries?.[p.query]?.entity, row ? String(row.id) : undefined, p.field);
  useHoldPopups(holdsPopups(proof.code, proof.busy));
  return <ContactProofView node={node} ctx={ctx} meta={useMeta(ctx, p.query)} data={data} proof={proof} />;
}

export function ContactProofView({ node, ctx, meta, data, proof }: { node: any; ctx: RenderCtx; meta: EntityMeta | null; data: Records; proof: Proof }) {
  const p = node.props;
  const th = useT();
  const row = data.res.rows[0] as Record<string, unknown> | undefined;
  const state = proof.step === 'proved' && row?.[p.field] ? 'proved' : provedOf(row, p.field, p.proven);
  const label = labelOf(ctx.doc.strings, meta, p.field);
  const mine = ownOf(row as any, (ctx.api as any)?.queries?.[p.query]?.entity);
  const title = p.title ?? interpolate(ctx.s('contact.title', 'Check your {field}'), { field: label });
  const none = ctx.s('contact.none', 'Nothing to check yet');
  let body;
  if (data.error) body = <ErrorState ctx={ctx} error={data.error} meta={meta} />;
  else if (!row) body = <BlockState kind={data.loading ? 'loading' : 'empty'} ctx={ctx} text={data.loading ? undefined : none} />;
  else
    body = (
      <View style={{ gap: th.space(2) }}>
        <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(2), alignItems: 'center' }}>
          <Txt>{String(row[p.field] ?? '')}</Txt>
          {state !== 'none' ? (
            <View testID="contact-state">
              <Txt style={{ fontSize: th.small, color: state === 'proved' ? undefined : th.c('text.muted') }}>
                {state === 'proved' ? ctx.s('contact.proved', 'Checked') : ctx.s('contact.unproved', 'Not checked')}
              </Txt>
            </View>
          ) : null}
        </View>
        {state === 'none' ? <Txt>{none}</Txt> : null}
        {mine && state === 'unproved' && proof.step === 'start' ? (
          <Btn primary label={ctx.s('contact.send', 'Send a code')} disabled={proof.busy || proof.wait > 0} busy={proof.busy} onPress={proof.send} />
        ) : null}
        {mine && state === 'unproved' && proof.step === 'sent' ? (
          <View style={{ gap: th.space(2) }}>
            <View role="status">
              <Txt>{interpolate(ctx.s('contact.sent', 'A code was sent to {address}'), { address: String(row[p.field]) })}</Txt>
            </View>
            <Txt aria-hidden style={{ fontWeight: '600' }}>
              {ctx.s('contact.code', 'Code')}
            </Txt>
            <Box
              th={th}
              aria-label={ctx.s('contact.code', 'Code')}
              inputMode="numeric"
              autoComplete="one-time-code"
              value={proof.code}
              onChangeText={proof.setCode}
              onSubmitEditing={proof.check}
            />
            <Btn primary label={ctx.s('contact.check', 'Check')} disabled={proof.busy || !checkable(proof.code)} busy={proof.busy} onPress={proof.check} />
            <Btn
              label={
                proof.wait > 0
                  ? interpolate(ctx.s('contact.resend_in', 'New code in {n} s'), { n: String(proof.wait) })
                  : ctx.s('contact.resend', 'Send a new code')
              }
              disabled={proof.busy || proof.wait > 0}
              onPress={proof.send}
            />
          </View>
        ) : null}
        {proof.error ? (
          <View role="alert" testID="contact-error">
            <Txt style={{ color: th.c('status.danger') }}>
              {interpolate(
                ctx.s(`reason.${proof.error.code}`, ctx.s('state.error', 'This cannot be shown right now.')),
                proof.error.params as Record<string, string>,
              )}
              {proof.error.code === 'identity.code_address_invalid' ? ` ${ctx.s('contact.kept', 'It stays saved, not checked.')}` : ''}
            </Txt>
          </View>
        ) : null}
      </View>
    );
  return (
    <Card>
      <View role="region" aria-label={title} aria-busy={data.loading || proof.busy || undefined} testID={`node-${node.id}`} style={{ gap: th.space(2) }}>
        <H level={2}>{title}</H>
        {body}
      </View>
    </Card>
  );
}
