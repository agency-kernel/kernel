// The guest's join page (row k-call-guests part 4): someone without an account joins one session's call by the address
// an organiser handed out (`?guest=<agency name>#<agency id>.<link>`). It is outside the signed-in app (main.tsx
// draws it alone): no sign-in, no settings, no screen document, no records, no crash reports; it reads only the
// agency's look and words beside the app (`theme/<name>/`: static files) and asks only `POST /v1/guest-join`, the link
// in the body, never in a URL. Every refusal, an address that is not a link included, is the one same line.
// - The agency's look (its theme's tokens and logo) and language (the browser's, among the agency's).
// - A line saying the guest joins with their camera and microphone only; before the window, from when they may join
//   (with the day when it is not today).
// - The device check, then the call as a guest: no chat, board, hands, background or screen share, whatever the
//   answer says (guest.ts); after leaving, a line and a way to join again while the link works.
import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from 'react';
import { useBrand } from '../../shell/brand-host.tsx';
import { START, step, type LiveRoom } from './logic.ts';
import { guestAgency, guestAnswer, guestFile, guestLanguage, guestOf, type GuestAnswer, type GuestFile } from './guest.ts';
import { LiveCall } from './live.tsx';
import { DeviceCheck } from './web.tsx';

/** The one route the page asks: the guest's join, with the agency's id and the link in the body. */
export const GUEST_JOIN = '/v1/guest-join';

async function askJoin(sent: { tenant: string; link: string }): Promise<GuestAnswer> {
  try {
    const r = await fetch(GUEST_JOIN, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(sent),
      credentials: 'omit',
      cache: 'no-store',
      referrerPolicy: 'no-referrer',
    });
    return guestAnswer(r.status, await r.json().catch(() => null));
  } catch {
    return 'failed';
  }
}

/** The agency's guest file and theme tokens (none without its name, or when a file is missing: the page's own look
 *  and English). */
function useAgency(name: string, scheme: 'light' | 'dark') {
  const [file, setFile] = useState<GuestFile | null>(null);
  const [vars, setVars] = useState<Record<string, string>>({});
  useEffect(() => {
    if (!name) return;
    let on = true;
    const at = `./theme/${encodeURIComponent(name)}`;
    fetch(`${at}/guest.json`, { credentials: 'omit' })
      .then((r) => (r.ok ? r.json() : null))
      .then((j) => on && setFile(guestFile(j)), () => {});
    fetch(`${at}/${scheme}-comfortable.json`, { credentials: 'omit' })
      .then((r) => (r.ok ? r.json() : null))
      .then(
        (j) => on && j && typeof j === 'object' && setVars(Object.fromEntries(Object.entries(j as Record<string, string>).map(([k, v]) => [`--${k.replace(/\./g, '-')}`, v]))),
        () => {},
      );
    return () => void (on = false);
  }, [name, scheme]);
  return { file, vars };
}

export function GuestPage({ search, hash, scheme }: { search: string; hash: string; scheme: 'light' | 'dark' }) {
  const name = guestAgency(search);
  // read once, at opening: what the join sends
  const [sent] = useState(() => guestOf(hash));
  const { file, vars } = useAgency(name, scheme);
  const brand = useBrand(name || undefined, scheme);
  const browser = typeof navigator !== 'undefined' ? (navigator.languages?.length ? navigator.languages : [navigator.language ?? '']) : [];
  const lang = guestLanguage(file?.locales ?? [], browser);
  const words = file?.strings[lang];
  const s = useCallback((key: string, fallback?: string) => words?.[key] ?? fallback ?? key, [words]);
  useEffect(() => void (document.documentElement.lang = lang), [lang]);
  // set again on each mount: React mounts twice in a development build, and an answer must still be shown
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    return () => void (live.current = false);
  }, []);
  const [asked, setAsked] = useState<GuestAnswer | 'asking'>(sent ? 'asking' : 'refused');
  const [st, dispatch] = useReducer(step, START);
  const [joins, setJoins] = useState(0);
  const ask = useCallback(
    (then?: (a: GuestAnswer) => void) => {
      if (!sent) return;
      setAsked('asking');
      void askJoin(sent).then((a) => {
        if (!live.current) return;
        setAsked(a);
        then?.(a);
      });
    },
    [sent],
  );
  // asked once at opening, also where React mounts the page twice (each join counts against the link's limits)
  const opened = useRef(false);
  useEffect(() => {
    if (opened.current) return;
    opened.current = true;
    ask();
  }, [ask]);
  const room = typeof asked === 'object' && 'room' in asked ? asked.room : null;
  const opensAt = typeof asked === 'object' && 'opensAt' in asked ? asked.opensAt : null;
  const renew = useMemo(
    () => (): Promise<LiveRoom | null> => (sent ? askJoin(sent).then((a) => (typeof a === 'object' && 'room' in a ? a.room.live : null)) : Promise.resolve(null)),
    [sent],
  );
  const join = () => {
    setJoins((n) => n + 1);
    dispatch({ kind: 'join' });
  };
  const again = () =>
    ask((a) => {
      if (typeof a === 'object' && 'room' in a) {
        setJoins((n) => n + 1);
        dispatch({ kind: 'rejoin' });
      }
    });
  // the time as the guest's browser writes it (its own clock and language), with the day when it is not today (a
  // link may be opened up to a day ahead)
  const at = (ms: number) => {
    const d = new Date(ms);
    const today = d.toDateString() === new Date().toDateString();
    return d.toLocaleString(browser[0] || lang, today ? { hour: '2-digit', minute: '2-digit' } : { weekday: 'long', day: 'numeric', month: 'long', hour: '2-digit', minute: '2-digit' });
  };
  const logo = brand?.logo.full ?? brand?.logo.mark;
  const title = s('video.title', 'Video call');
  return (
    <div className="app" data-state="guest" data-scheme={scheme} style={vars as any}>
      <main className="guest-page">
        {logo ? <img className="signed-out-logo" src={logo} alt="" /> : null}
        <section className="block video-call" data-phase={st.phase} data-guest={typeof asked === 'string' ? asked : room ? 'room' : 'later'} aria-label={title}>
          <h1>{title}</h1>
          <p>{s('video.guest.as', 'You join as a guest: your camera and microphone only.')}</p>
          {asked === 'asking' && <p role="status">{s('video.loading', 'Getting the call ready...')}</p>}
          {asked === 'refused' && (
            <p role="alert" data-guest-refused>
              {s('video.guest.refused', 'This link does not let you join a call. Ask the person who sent it for a new one.')}
            </p>
          )}
          {asked === 'failed' && (
            <div className="vc-actions">
              <p role="alert">{s('video.guest.failed', 'That did not work. Try again.')}</p>
              <button className="btn" type="button" onClick={() => ask()}>
                {s('video.try_again', 'Try again')}
              </button>
            </div>
          )}
          {opensAt !== null && (
            <div className="vc-actions">
              <p role="status" data-guest-from>
                {s('video.guest.from', 'You can join from {time}. Come back then.').replace('{time}', at(opensAt))}
              </p>
              <button className="btn" type="button" onClick={() => ask()}>
                {s('video.try_again', 'Try again')}
              </button>
            </div>
          )}
          {room && (st.phase === 'check' || st.phase === 'ready') && <DeviceCheck key={st.round} s={s} state={st} dispatch={dispatch} />}
          {room && st.phase === 'ready' && (
            <div className="vc-actions">
              <button className="btn" type="button" onClick={() => dispatch({ kind: 'retest' })}>
                {s('video.retest', 'Test again')}
              </button>
              <button type="button" className="btn primary" data-call-join onClick={join}>
                {s('video.join', 'Join the call')}
              </button>
            </div>
          )}
          {room && st.phase === 'in_call' && <LiveCall key={joins} room={room.live} renew={renew} s={s} onLeft={() => dispatch({ kind: 'hang_up' })} />}
          {room && st.phase === 'after' && (
            <div className="vc-actions">
              <p role="status">{s('video.guest.gone', 'You have left the call.')}</p>
              <button className="btn" type="button" onClick={again}>
                {s('video.rejoin', 'Join again')}
              </button>
            </div>
          )}
        </section>
      </main>
    </div>
  );
}
