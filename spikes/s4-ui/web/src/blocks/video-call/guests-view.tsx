// Row k-call-guests part 3: an organiser's guest links on the call page. The list is asked once the page opens; any
// refusal (not an organiser of the session, guests off, the session over or no longer live) draws nothing, so only
// an organiser ever sees the part. "Add a guest" makes a link and shows its address once, with Copy: the server
// keeps only its hash, so it is never shown again, and leaving the page drops it. Each link is listed with its end and
// how many guests joined with it, and an open one can be revoked, which is final. The page never keeps an address.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { RecordsApi } from '@s4/runtime';
import { evalArgs } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { guestAddress, guestLinks, type GuestLink } from './logic.ts';

type Answer = { ok: boolean; body?: unknown; status?: number };
export type GuestsApi = { list: () => Promise<Answer>; make: () => Promise<Answer>; revoke: (link: string) => Promise<Answer> };

/** The block's guest-link routes (`guests`), or undefined: none, or calls the document does not carry (a role that
 *  may not make them). */
export function guestsApi(p: any, ctx: RenderCtx): GuestsApi | undefined {
  const g = p.guests;
  const api = ctx.api as Partial<RecordsApi>;
  const list = g && ctx.doc.calls?.[g.list?.call];
  const make = g && ctx.doc.calls?.[g.make?.call];
  const revoke = g && ctx.doc.calls?.[g.revoke?.call];
  if (!list || !make || !revoke || typeof api.call !== 'function') return undefined;
  const args = evalArgs(g.args, ctx.scope);
  return {
    list: () => api.call!(g.list.call, list, args, {}) as Promise<Answer>,
    make: () => api.call!(g.make.call, make, args, {}) as Promise<Answer>,
    revoke: (link) => api.call!(g.revoke.call, revoke, { ...args, link }, {}) as Promise<Answer>,
  };
}

export function GuestLinks({ ctx, api }: { ctx: RenderCtx; api: GuestsApi }) {
  // undefined while the list is asked, null when it was refused: nothing is drawn
  const [links, setLinks] = useState<GuestLink[] | null | undefined>(undefined);
  const [made, setMade] = useState<{ id: string; address: string; expiresAt: number } | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [copied, setCopied] = useState(false);
  const live = useRef(true);
  // set again on each mount (React mounts twice in a development build)
  useEffect(() => {
    live.current = true;
    return () => void (live.current = false);
  }, []);
  // the list is read again after each change: only the newest read is shown, so an older answer arriving late
  // never shows a revoked link as open again. Only a refusal (not found) hides the part; any other failed read keeps
  // what was shown, so a failed change's alert and an address just made stay
  const reads = useRef(0);
  const read = useCallback(() => {
    const n = ++reads.current;
    return api
      .list()
      .catch(() => ({ ok: false }) as Answer)
      .then((r) => live.current && n === reads.current && setLinks((l) => (r.ok ? guestLinks(r.body) : l && r.status !== 404 ? l : null)));
  }, [api]);
  useEffect(() => void read(), [read]);
  if (!links) return null;
  const time = (at: number) => new Intl.DateTimeFormat(ctx.locale, { hour: '2-digit', minute: '2-digit' }).format(at);
  const act = (run: () => Promise<Answer>, then: (r: Answer) => void) => {
    setBusy(true);
    setFailed(false);
    run()
      .catch(() => ({ ok: false }) as Answer)
      .then((r) => {
        if (!live.current) return;
        setBusy(false);
        if (!r.ok) setFailed(true);
        else then(r);
        return read();
      });
  };
  const invite = () =>
    act(api.make, (r) => {
      setCopied(false);
      const m = guestAddress(window.location.href, r.body);
      if (m) setMade(m);
      else setFailed(true);
    });
  const copy = () => {
    if (!made) return;
    void navigator.clipboard?.writeText(made.address).then(
      () => live.current && setCopied(true),
      () => undefined,
    );
  };
  const now = Date.now();
  return (
    <section className="vc-guests" aria-labelledby="vc-guests-title" data-call-guests>
      <h3 id="vc-guests-title">{ctx.s('video.guests.title', 'Guests')}</h3>
      <p className="vc-note">{ctx.s('video.guests.about', 'A guest joins with camera and microphone only, without an account. Anyone with the address can join until it ends or you revoke it.')}</p>
      <button className="btn primary" type="button" disabled={busy} onClick={invite}>
        {ctx.s('video.guests.invite', 'Add a guest')}
      </button>
      {made && (
        <div className="vc-guest-made" data-call-guest-made>
          <label htmlFor="vc-guest-address">{ctx.s('video.guests.address', 'The guest’s address, shown only now')}</label>
          <input id="vc-guest-address" readOnly value={made.address} onFocus={(e) => e.currentTarget.select()} />
          <button className="btn" type="button" onClick={copy}>
            {ctx.s('video.guests.copy', 'Copy')}
          </button>
          <p className="vc-note" role="status">
            {copied ? ctx.s('video.guests.copied', 'Copied.') + ' ' : ''}
            {ctx.s('video.guests.until', 'It works until {time}.').replace('{time}', time(made.expiresAt))}
          </p>
        </div>
      )}
      {failed && <p role="alert">{ctx.s('video.guests.failed', 'That did not work. Try again.')}</p>}
      {links.length > 0 && (
        <ul className="vc-guest-links">
          {links.map((l) => {
            const open = !l.revoked && l.expiresAt > now;
            return (
              <li key={l.id} data-guest-link={l.id} data-usable={open ? 'yes' : 'no'}>
                <span>
                  {l.revoked
                    ? ctx.s('video.guests.revoked', 'Revoked')
                    : open
                      ? ctx.s('video.guests.until', 'It works until {time}.').replace('{time}', time(l.expiresAt))
                      : ctx.s('video.guests.ended', 'Over')}{' '}
                  · {ctx.s('video.guests.joins', 'Joined: {n}').replace('{n}', String(l.joins))}
                </span>
                {open && (
                  <button className="btn" type="button" disabled={busy} onClick={() => act(() => api.revoke(l.id), () => setMade((m) => (m?.id === l.id ? null : m)))}>
                    {ctx.s('video.guests.revoke', 'Revoke')}
                  </button>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
