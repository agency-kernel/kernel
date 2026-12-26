// A `link_from` action with `offered` (ADR 043, learning content): the link lives a minute, so it is asked for at the
// click. The page asks the `offered` route when it shows the action; a refusal shows nothing.
import { useEffect, useState } from 'react';
import type { DocAction } from '@s4/schema';
import { celBool, evalArgs, interpolate, serverLink, type RecordsApi, type Row } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';

type LinkAction = Extract<DocAction, { kind: 'link_from' }>;

export function LinkAtClick({ a, ctx, row }: { a: LinkAction & { offered: { call: string } }; ctx: RenderCtx; row?: Row }) {
  const [offered, setOffered] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const visible = !a.show_if || celBool(a.show_if, { ...ctx.scope, row });
  const args = evalArgs(a.args, { ...ctx.scope, row });
  const key = JSON.stringify(args);
  const ask = (call: string) => {
    const api = ctx.api as Partial<RecordsApi>;
    const decl = ctx.doc.calls?.[call];
    if (!decl || !api.call) return Promise.resolve(null);
    return api.call(call, decl, args, {}).catch(() => null);
  };
  useEffect(() => {
    setOffered(false);
    setError('');
    if (!visible) return;
    let live = true;
    void ask(a.offered.call).then((r) => live && setOffered(r?.ok === true));
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [a.offered.call, key, visible]);
  if (!visible || !offered) return null;

  const open = async () => {
    setBusy(true);
    setError('');
    // Opened by the click itself: a browser blocks a window opened after an answer.
    const tab = window.open('about:blank', '_blank');
    if (tab) tab.opener = null;
    const r = await ask(a.call);
    const origin = (ctx.api as Partial<RecordsApi>).origin?.() ?? '';
    const href = r?.ok ? serverLink(r.body?.[a.field], a.hosts, origin) : null;
    setBusy(false);
    if (href) return tab ? tab.location.replace(href) : window.location.assign(href);
    tab?.close();
    const why = r && !r.ok ? r.errors[0] : undefined;
    const fallback = ctx.s('state.error');
    setError(why ? interpolate(ctx.s(`reason.${why.code}`, fallback), why.params) : fallback);
  };
  return (
    <>
      <button type="button" className="btn" disabled={busy} aria-busy={busy || undefined} data-link-from={a.call} onClick={() => void open()}>
        {a.label}
      </button>
      {error && <span role="alert">{error}</span>}
    </>
  );
}
