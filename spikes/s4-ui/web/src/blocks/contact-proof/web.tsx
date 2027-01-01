// `contact-proof@1` on the web (k-contact-verify-screen): the reader's own contact, whether it is checked, and the steps
// to check it with a code: send one, type it, check it; a new one only after a wait. Refusals read as the kernel's
// reasons, in the reader's language, the wait with them.
import { interpolate } from '@s4/runtime';
import { useBinding, useHoldPopups, type NodeProps } from '@s4/runtime/host';
import { BlockState, ErrorState } from '../../block-state.tsx';
import { recordFieldLabel, useMeta } from '../../records-blocks.tsx';
import { useContactProof } from './hooks.ts';
import { checkable, holdsPopups, ownOf, provedOf } from './logic.ts';
import './styles.css';

export function ContactProofBlock({ node, ctx }: NodeProps) {
  const p = node.props;
  const meta = useMeta(ctx, p.query);
  const { res, loading } = useBinding(p, ctx);
  const row = res.rows[0] as Record<string, unknown> | undefined;
  const entity = (ctx.api as any)?.queries?.[p.query]?.entity;
  const proof = useContactProof(ctx, entity, row ? String(row.id) : undefined, p.field);
  useHoldPopups(holdsPopups(proof.code, proof.busy));
  const state = proof.step === 'proved' && row?.[p.field] ? 'proved' : provedOf(row, p.field, p.proven);
  const label = recordFieldLabel(ctx, meta, p.field);
  const mine = ownOf(row as any, entity);
  const id = `contact-${node.id}`;
  return (
    <section
      className="block contact-proof"
      data-node={node.id}
      data-state={state}
      aria-labelledby={`${id}-title`}
      aria-busy={loading || proof.busy || undefined}
    >
      <h2 id={`${id}-title`}>{p.title ?? interpolate(ctx.s('contact.title', 'Check your {field}'), { field: label })}</h2>
      {res.error ? (
        <ErrorState ctx={ctx} error={res.error} meta={meta} />
      ) : !row ? (
        loading ? (
          <BlockState kind="loading" ctx={ctx} />
        ) : (
          <p data-empty>{ctx.s('contact.none', 'Nothing to check yet')}</p>
        )
      ) : (
        <>
          <p className="contact-value">
            <span>{String(row[p.field] ?? '')}</span>{' '}
            <span className="contact-badge" data-proved={state === 'proved' || undefined}>
              {state === 'proved' ? ctx.s('contact.proved', 'Checked') : state === 'unproved' ? ctx.s('contact.unproved', 'Not checked') : ''}
            </span>
          </p>
          {state === 'none' && <p data-empty>{ctx.s('contact.none', 'Nothing to check yet')}</p>}
          {mine && state === 'unproved' && proof.step === 'start' && (
            <button type="button" className="btn primary" data-send disabled={proof.busy || proof.wait > 0} onClick={proof.send}>
              {ctx.s('contact.send', 'Send a code')}
            </button>
          )}
          {mine && state === 'unproved' && proof.step === 'sent' && (
            <form
              className="contact-check"
              onSubmit={(e) => {
                e.preventDefault();
                proof.check();
              }}
            >
              <p role="status">{interpolate(ctx.s('contact.sent', 'A code was sent to {address}'), { address: String(row[p.field]) })}</p>
              <label htmlFor={`${id}-code`}>{ctx.s('contact.code', 'Code')}</label>
              <input id={`${id}-code`} inputMode="numeric" autoComplete="one-time-code" value={proof.code} onChange={(e) => proof.setCode(e.target.value)} />
              <button type="submit" className="btn primary" data-check disabled={proof.busy || !checkable(proof.code)}>
                {ctx.s('contact.check', 'Check')}
              </button>
              <button type="button" className="btn" data-send disabled={proof.busy || proof.wait > 0} onClick={proof.send}>
                {proof.wait > 0
                  ? interpolate(ctx.s('contact.resend_in', 'New code in {n} s'), { n: String(proof.wait) })
                  : ctx.s('contact.resend', 'Send a new code')}
              </button>
            </form>
          )}
          {proof.error && (
            <p className="contact-error" role="alert" data-reason={proof.error.code}>
              {interpolate(
                ctx.s(`reason.${proof.error.code}`, ctx.s('state.error', 'This cannot be shown right now.')),
                proof.error.params as Record<string, string>,
              )}
              {proof.error.code === 'identity.code_address_invalid' ? ` ${ctx.s('contact.kept', 'It stays saved, not checked.')}` : ''}
            </p>
          )}
        </>
      )}
    </section>
  );
}
