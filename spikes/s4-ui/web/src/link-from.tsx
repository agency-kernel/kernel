// A `link_from` action (G11, a session's join link): the URL is the server's answer for this record, asked when the
// action is shown, and offered only when it passes the tenant's hosts. Shared by the action bar and the detail block.
import { useEffect, useState } from 'react';
import type { DocAction } from '@s4/schema';
import { allowedLink, celBool, evalArgs, type RecordsApi, type Row } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { LinkAtClick } from './link-at-click.tsx';

type Props = { a: Extract<DocAction, { kind: 'link_from' }>; ctx: RenderCtx; row?: Row };

export function LinkFrom({ a, ctx, row }: Props) {
  return a.offered ? <LinkAtClick a={{ ...a, offered: a.offered }} ctx={ctx} row={row} /> : <LinkShown a={a} ctx={ctx} row={row} />;
}

/** A link the server gives for this record (G11): asked from the GET route when shown, offered only when the route
 * answers and its URL passes the tenant's hosts (`allowedLink`); a refusal, an unknown record or another host shows
 * nothing, and so does a newer answer arriving for other arguments. */
function LinkShown({ a, ctx, row }: Props) {
  // undefined while the route has not answered; null once it offered nothing (marked, hidden, for tests and tools)
  const [href, setHref] = useState<string | null | undefined>(undefined);
  const visible = !a.show_if || celBool(a.show_if, { ...ctx.scope, row });
  const args = evalArgs(a.args, { ...ctx.scope, row });
  const key = JSON.stringify(args);
  useEffect(() => {
    setHref(undefined);
    const decl = ctx.doc.calls?.[a.call];
    const api = ctx.api as Partial<RecordsApi>;
    if (!visible || !decl || typeof api.call !== 'function') return setHref(null);
    let live = true;
    api
      .call(a.call, decl, args, {})
      .then((r) => live && setHref(r.ok ? allowedLink(r.body?.[a.field], a.hosts) : null))
      .catch(() => live && setHref(null));
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [a.call, a.field, a.hosts.join(' '), key, visible]);
  if (!visible || href === undefined) return null;
  if (href === null) return <span hidden data-link-from={a.call} data-link-state="none" />;
  return (
    <a className="btn" href={href} target="_blank" rel="noopener noreferrer" data-link-from={a.call}>
      {a.label}
    </a>
  );
}
