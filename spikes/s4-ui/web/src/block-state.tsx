// G-UX-1, G37: the states a web data block shows instead of its content, as the native kit's BlockState does:
// loading (busy, a spinner and the "Loading" text) and error (the refusal's reason, else the general error text,
// never a raw code, and a Retry button that reads the page's bindings again).
import type { ReasonCode } from '@s4/schema';
import { interpolate, type EntityMeta } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';

export function BlockState({ kind, ctx, text }: { kind: 'loading' | 'error'; ctx: RenderCtx; text?: string }) {
  if (kind === 'loading')
    return (
      <div className="block-state" data-state="loading" role="status" aria-busy="true">
        <span className="spinner" aria-hidden="true" />
        {ctx.s('state.loading', 'Loading')}
      </div>
    );
  return (
    <div className="block-state" data-state="error" role="alert">
      <span>{text ?? ctx.s('state.error', 'This cannot be shown right now.')}</span>
      {ctx.refresh ? (
        <button type="button" className="btn" data-retry onClick={ctx.refresh}>
          {ctx.s('state.retry', 'Retry')}
        </button>
      ) : null}
    </div>
  );
}

/** The error state of a failed read: the screen strings' reason text, else the pack's, else the general error text. */
export function ErrorState({ ctx, error, meta }: { ctx: RenderCtx; error: ReasonCode; meta?: EntityMeta | null }) {
  const general = ctx.s('state.error', 'This cannot be shown right now.');
  const text = ctx.s(`reason.${error.code}`, meta?.messages?.[`reason.${error.code}`] ?? general);
  return <BlockState kind="error" ctx={ctx} text={interpolate(text, error.params as Record<string, string>)} />;
}
