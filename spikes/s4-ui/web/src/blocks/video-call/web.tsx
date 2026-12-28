// `video-call@1` on the web: the call page of one session. First the device test: the camera's own preview and a
// microphone level meter, each device asked separately so one refusal still tests the other; the streams never leave
// the browser and are stopped before joining (the room needs the devices) and when the page goes. Then the join
// button, only with a room the join route gave and the block's hosts allow: a room link opens in its own window
// (`noopener`: it cannot reach this page), a LiveKit room is joined with the person's own token: the tab's call shell
// holds it (`shell.ts`, `dock.tsx`), so the call stays up in a small window on other pages, and opening this page again
// shows it here at full size. After leaving, the report prompt. Row k-call-guests: a person the join route gives
// nothing (staff not in the call) and whose page carries the watch route gets "Watch the call" in place of the device
// test: the route is asked only on that click, since each answer with a room records the watch, and the call is
// watched in the call shell like any other (no devices, no controls: `live.tsx`). A watch lasts its token: asking
// again is a new watch, recorded again, so it is never renewed by itself.
import { useEffect, useMemo, useReducer, useRef, useState, useSyncExternalStore } from 'react';
import type { RecordsApi } from '@s4/runtime';
import { evalArgs } from '@s4/runtime';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import { deviceResult, HEARD_LEVEL, levelOf, liveRoom, roomLink, START, step, watchAnswer, type DeviceResult, type LiveRoom } from './logic.ts';
import { callShell } from './shell.ts';
import type { BoardApi, CallAnswer } from './board-view.tsx';
import type { ChatApi } from './chat-view.tsx';
import type { AssistantApi } from './assistant-view.tsx';
import type { HandApi } from './controls.tsx';
import { GuestLinks, guestsApi } from './guests-view.tsx';
import './styles.css';

export function VideoCall({ node, ctx }: NodeProps) {
  // one call page per join: going straight from one session's call page to another's starts afresh, so a room
  // asked for one session is never filed under the other
  return <CallPage key={callKey(node.props, ctx)} node={node} ctx={ctx} />;
}

function CallPage({ node, ctx }: NodeProps) {
  const p = node.props;
  const [room, refused] = useRoom(p, ctx);
  const key = callKey(p, ctx);
  // this page's own call still under way (the person went to another page and came back): show it, no test again
  const [s, dispatch] = useReducer(step, START, (st) => (callShell.current()?.key === key ? { ...st, phase: 'in_call' as const } : st));
  const call = useSyncExternalStore(callShell.subscribe, callShell.current, callShell.current);
  const mine = call?.key === key;
  // the person left from the small window, or another call replaced this one: the call is over here too
  const wasMine = useRef(mine);
  useEffect(() => {
    if (wasMine.current && !mine) dispatch({ kind: 'hang_up' });
    wasMine.current = mine;
  }, [mine]);
  useEffect(() => {
    if (s.phase === 'in_call' && room?.live) callShell.start({ room: room.live, renew: room.renew, board: boardApi(p, ctx), hand: handApi(p, ctx), chat: chatApi(p, ctx), assistant: room.live.assistant ? assistantApi(p, ctx) : undefined, key, home: window.location.hash, s: ctx.s });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [s.phase, room?.live?.token, key]);
  const link = room && room.link;
  const title: string = p.title ?? ctx.s('video.title', 'Video call');
  // not in the call (the join route answered not found, not another failure or an answer this page may not use),
  // and the page may ask to watch it: no device test, no join, the watch part instead. During and after a call, what
  // that call was decides (review rev8 #155: a participant whose window closed while they were away from the page is
  // asked the join route again, refused, and must still get the report prompt)
  const watch = watchApi(p, ctx);
  const watched = useRef(false);
  const held = callShell.current();
  if (held?.key === key) watched.current = held.room.watcher;
  // Row k-call-rating: whether the call this page held asked to rate it, kept after it ends; once answered here, not
  // asked again on this page (a later join answer says it from the server)
  const rate = ratingApi(p, ctx);
  const toRate = useRef(false);
  if (held?.key === key) toRate.current = held.room.rating;
  const [rated, setRated] = useState<RateEnd | null>(null);
  // Row k-call-guests part 3: the organiser's guest links, whatever the join answers (an organiser may hand links out
  // before the window opens) and in every phase, last on the page so it stays put when the person joins: an address
  // just made is not lost by joining. The part draws nothing for anyone the list refuses.
  const guests = useMemoGuests(p, ctx);
  const watchOnly = !!watch && (s.phase === 'in_call' || s.phase === 'after' ? watched.current : room === null && refused);
  const startWatch = (live: LiveRoom) => {
    watched.current = true;
    // staff who watch read the chat (the server answers them read only), nothing else of the call's
    callShell.start({ room: live, renew: () => Promise.resolve(null), chat: chatApi(p, ctx), key, home: window.location.hash, s: ctx.s });
    dispatch({ kind: 'watch' });
  };
  const join = () => {
    if (!room) return;
    if (room.link) window.open(room.link, '_blank', 'noopener,noreferrer');
    dispatch({ kind: 'join' });
  };
  return (
    <section className="block video-call" data-node={node.id} data-phase={s.phase} aria-label={title}>
      <h2>{title}</h2>
      {(s.phase === 'check' || s.phase === 'ready') && !watchOnly && <DeviceCheck key={s.round} s={ctx.s} state={s} dispatch={dispatch} />}
      {watchOnly && s.phase !== 'in_call' && <WatchPart ctx={ctx} ask={watch} hosts={p.hosts ?? []} after={s.phase === 'after'} onRoom={startWatch} />}
      {s.phase === 'ready' && !watchOnly && (
        <div className="vc-actions">
          <button className="btn" type="button" onClick={() => dispatch({ kind: 'retest' })}>
            {ctx.s('video.retest', 'Test again')}
          </button>
          {room ? (
            <button type="button" className="btn primary" data-call-join onClick={join}>
              {ctx.s('video.join', 'Join the call')}
            </button>
          ) : (
            <p className="vc-note" role="status" data-call-link={room === null ? 'none' : 'pending'}>
              {room === null ? ctx.s('video.unavailable', 'The call is not available to you right now.') : ctx.s('video.loading', 'Getting the call ready...')}
            </p>
          )}
        </div>
      )}
      {s.phase === 'in_call' && (room?.live || mine) && <CallPlace />}
      {s.phase === 'in_call' && room?.link && (
        <div className="vc-actions">
          <p role="status">{ctx.s('video.in_call', 'The call is in its own window.')}</p>
          <button type="button" className="btn primary" onClick={() => dispatch({ kind: 'hang_up' })}>
            {ctx.s('video.hang_up', 'I have left the call')}
          </button>
        </div>
      )}
      {s.phase === 'after' && !watchOnly && (
        <div className="vc-actions" data-call-report>
          <p role="status">{ctx.s('video.over', 'The call is over.')}</p>
          {rate && (toRate.current || rated) && <RatePart ctx={ctx} send={rate} outcome={rated} onEnd={(end) => (toRate.current = false, setRated(end))} />}
          {p.after_call && (
            <>
              <p>{ctx.s('video.report_prompt', 'How did it go? Write it down while it is fresh.')}</p>
              <button type="button" className="btn primary" onClick={() => ctx.navigate(p.after_call.route, evalArgs(p.after_call.args, ctx.scope))}>
                {p.after_call.label}
              </button>
            </>
          )}
          {room && (
            <button className="btn" type="button" onClick={() => (link && window.open(link, '_blank', 'noopener,noreferrer'), dispatch({ kind: 'rejoin' }))}>
              {ctx.s('video.rejoin', 'Join again')}
            </button>
          )}
        </div>
      )}
      {guests && !watchOnly && <GuestLinks ctx={ctx} api={guests} />}
    </section>
  );
}

/** The guest-link routes, made once per call page: the part asks its list again only when they change. */
function useMemoGuests(p: any, ctx: RenderCtx) {
  const key = JSON.stringify([p.guests ?? null, evalArgs(p.guests?.args, ctx.scope)]);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => guestsApi(p, ctx), [key, ctx.doc]);
}

/** The join this page's call comes from: the same call page opened again finds its call by it. */
function callKey(p: any, ctx: RenderCtx): string {
  return JSON.stringify([p.join?.call ?? '', evalArgs(p.join?.args, ctx.scope)]);
}

/** The call page's place for the full-size call: the app frame's call dock lies over it while it is shown. */
function CallPlace() {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    callShell.setSlot(ref.current);
    return () => callShell.setSlot(null);
  }, []);
  return <div className="vc-place" ref={ref} data-call-place />;
}

/** The session's board routes (the block's `board` calls, row k-call-whiteboard), or undefined: no board, or a call
 * the document does not carry (the compiler drops a board whose calls the principal may not make). */
function boardApi(p: any, ctx: RenderCtx): BoardApi | undefined {
  const b = p.board;
  const api = ctx.api as Partial<RecordsApi>;
  const decls = ctx.doc.calls ?? {};
  if (!b || typeof api.call !== 'function' || ![b.read, b.stroke, b.clear, b.drawer].every((c) => decls[c?.call])) return undefined;
  const args = evalArgs(b.args, ctx.scope);
  const call = (id: string, body: Record<string, unknown>) => api.call!(id, decls[id], args, body) as Promise<CallAnswer>;
  return {
    read: () => call(b.read.call, {}),
    stroke: (st) => call(b.stroke.call, st),
    clear: () => call(b.clear.call, {}),
    drawer: (party) => call(b.drawer.call, { party_id: party }),
  };
}

/** The session's hand route (the block's `hand` call, row k-call-controls), or undefined: no hand, or a call the
 * document does not carry. `party` is another's hand (the animator lowers it); none: one's own. */
function handApi(p: any, ctx: RenderCtx): HandApi | undefined {
  const h = p.hand;
  const api = ctx.api as Partial<RecordsApi>;
  const decls = ctx.doc.calls ?? {};
  if (!h || typeof api.call !== 'function' || !decls[h.call]) return undefined;
  const args = evalArgs(h.args, ctx.scope);
  return (up, party) => api.call!(h.call, decls[h.call], args, party ? { up, party_id: party } : { up }) as Promise<CallAnswer>;
}

/** The session's chat routes (the block's `chat` calls, row k-call-chat-files), or undefined: no chat, or a call the
 * document does not carry (a role that may not make it gets no chat). Who reads and who writes is the server's. */
function chatApi(p: any, ctx: RenderCtx): ChatApi | undefined {
  const c = p.chat;
  const api = ctx.api as Partial<RecordsApi>;
  const decls = ctx.doc.calls ?? {};
  if (!c || typeof api.call !== 'function' || ![c.read, c.send].every((x) => decls[x?.call])) return undefined;
  const args = evalArgs(c.args, ctx.scope);
  const call = (id: string, body: Record<string, unknown>) => api.call!(id, decls[id], args, body) as Promise<CallAnswer>;
  return { read: () => call(c.read.call, {}), send: (body) => call(c.send.call, { body }) };
}

/** The session assistant's route (the block's `assistant` call, f-ai-assistant), or undefined: none, or a call the
 * document does not carry. Whether this person is offered it is the join answer's (`room.assistant`). */
function assistantApi(p: any, ctx: RenderCtx): AssistantApi | undefined {
  const a = p.assistant;
  const api = ctx.api as Partial<RecordsApi>;
  const decl = a && ctx.doc.calls?.[a.call];
  if (!decl || typeof api.call !== 'function') return undefined;
  const args = evalArgs(a.args, ctx.scope);
  return (messages) => api.call!(a.call, decl, args, { messages }) as Promise<CallAnswer>;
}

/** The session's rating route (the block's `rating` call, row k-call-rating), or undefined: no rating, or a call the
 * document does not carry (a role that may not make it). */
function ratingApi(p: any, ctx: RenderCtx): ((stars: number | null) => Promise<{ ok: boolean; status?: number }>) | undefined {
  const r = p.rating;
  const api = ctx.api as Partial<RecordsApi>;
  const decl = r && ctx.doc.calls?.[r.call];
  if (!decl || typeof api.call !== 'function') return undefined;
  const args = evalArgs(r.args, ctx.scope);
  return (stars) => api.call!(r.call, decl, args, { stars }) as Promise<{ ok: boolean; status?: number }>;
}

/** How the question ended: answered (thanks), refused for good (the server no longer takes an answer: the hours are
 * over, the session is no longer live), or put aside ("Not now" that could not be sent). */
type RateEnd = 'thanks' | 'refused' | 'aside';

/** "How was the call?" after hanging up: five stars or "Not now", sent once (either is an answer: not asked again),
 * then thanks. Already answered (another tab, a second click that raced): thanks too. A "not found" will never pass
 * (review rev7 #196): the question closes and says so. Another failure says so and lets the person try again, except
 * after "Not now", which closes the question whatever the answer. */
function RatePart({ ctx, send, outcome, onEnd }: { ctx: RenderCtx; send: (stars: number | null) => Promise<{ ok: boolean; status?: number }>; outcome: RateEnd | null; onEnd: (end: RateEnd) => void }) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  if (outcome === 'thanks') return <p role="status" data-call-rated>{ctx.s('video.rating.thanks', 'Thank you.')}</p>;
  if (outcome === 'refused') return <p role="status" data-call-rated="refused">{ctx.s('video.rating.closed', 'This call can no longer be rated.')}</p>;
  if (outcome === 'aside') return null;
  const answer = (stars: number | null) => {
    if (busy) return;
    setBusy(true);
    setFailed(false);
    const failure = () => (stars === null ? onEnd('aside') : (setFailed(true), setBusy(false)));
    send(stars).then(
      (r) => (r.ok || r.status === 409 ? onEnd('thanks') : r.status === 404 ? onEnd('refused') : failure()),
      failure,
    );
  };
  return (
    <div className="vc-rating" role="group" aria-label={ctx.s('video.rating.ask', 'How was the call?')} data-call-rating>
      <p>{ctx.s('video.rating.ask', 'How was the call?')}</p>
      <div className="vc-stars">
        {[1, 2, 3, 4, 5].map((n) => (
          <button className="btn" key={n} type="button" disabled={busy} data-stars={n} aria-label={ctx.s(`video.rating.stars_${n}`, `${n} of 5`)} onClick={() => answer(n)}>
            {'\u2605'}
          </button>
        ))}
      </div>
      <button className="btn" type="button" disabled={busy} onClick={() => answer(null)}>
        {ctx.s('video.rating.not_now', 'Not now')}
      </button>
      {failed && <p role="alert">{ctx.s('video.rating.failed', 'Your answer could not be sent. Try again.')}</p>}
    </div>
  );
}

/** The session's watch route (the block's `watch` call, row k-call-guests), or undefined: no watch, or a call the
 * document does not carry (a role that may not make it). */
function watchApi(p: any, ctx: RenderCtx): (() => Promise<{ ok: boolean; body?: unknown }>) | undefined {
  const w = p.watch;
  const api = ctx.api as Partial<RecordsApi>;
  const decl = w && ctx.doc.calls?.[w.call];
  if (!decl || typeof api.call !== 'function') return undefined;
  const args = evalArgs(w.args, ctx.scope);
  return () => api.call!(w.call, decl, args, {}) as Promise<{ ok: boolean; body?: unknown }>;
}

/** "Watch the call" for staff not in it: says that watching is recorded, asks the watch route on the click only, and
 * says when watching opens or that it was refused. */
function WatchPart({
  ctx,
  ask,
  hosts,
  after,
  onRoom,
}: {
  ctx: RenderCtx;
  ask: () => Promise<{ ok: boolean; body?: unknown }>;
  hosts: readonly string[];
  after: boolean;
  onRoom: (live: LiveRoom) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ opensAt: number } | 'refused' | undefined>(undefined);
  const live = useRef(true);
  useEffect(() => () => void (live.current = false), []);
  const go = () => {
    setBusy(true);
    ask()
      .then((r) => watchAnswer(r.ok, r.ok ? r.body : null, hosts))
      .catch(() => null)
      .then((a) => {
        if (!live.current) return;
        setBusy(false);
        if (a && 'live' in a) return onRoom(a.live);
        setSaid(a && 'opensAt' in a ? a : 'refused');
      });
  };
  const time = (at: number) => new Intl.DateTimeFormat(ctx.locale, { hour: '2-digit', minute: '2-digit' }).format(at);
  return (
    <div className="vc-actions" data-call-watch>
      {after && <p role="status">{ctx.s('video.watch.ended', 'You stopped watching.')}</p>}
      <p>{ctx.s('video.watch.offer', "You can't join this call right now. Staff who may watch it can do so here; each watch is recorded.")}</p>
      <button type="button" className="btn primary" disabled={busy} onClick={go}>
        {ctx.s('video.watch.start', 'Watch the call')}
      </button>
      {said && (
        <p className="vc-note" role="status" data-call-watch-said={said === 'refused' ? 'refused' : 'later'}>
          {said === 'refused'
            ? ctx.s('video.watch.refused', 'You may not watch this call right now.')
            : ctx.s('video.watch.from', 'You may watch from {time}.').replace('{time}', time(said.opensAt))}
        </p>
      )}
    </div>
  );
}

/** The room to join: a link to open or a LiveKit room to join in the page; undefined while the join route has not
 * answered, null when it offered nothing this page may use; and whether the route refused (the person is not in the
 * call, or not now), as against answering a room this page may not use. */
type JoinRoom = { link: string; live?: undefined } | { link?: undefined; live: LiveRoom; renew: () => Promise<LiveRoom | null> };

function useRoom(p: any, ctx: RenderCtx): [JoinRoom | null | undefined, boolean] {
  const [room, setRoom] = useState<JoinRoom | null | undefined>(undefined);
  const [refused, setRefused] = useState(false);
  const args = evalArgs(p.join?.args, ctx.scope);
  const key = JSON.stringify(args);
  useEffect(() => {
    setRoom(undefined);
    setRefused(false);
    const decl = ctx.doc.calls?.[p.join?.call];
    const api = ctx.api as Partial<RecordsApi>;
    if (!decl || typeof api.call !== 'function') return setRoom(null);
    let live = true;
    api
      .call(p.join.call, decl, args, {})
      .then((r) => {
        if (!live) return;
        // only "not found" says the person is not in the call (or not now); another failure is no refusal
        setRefused(!r.ok && r.status === 404);
        const body = r.ok ? r.body : null;
        const lk = liveRoom(r.ok, body, p.hosts ?? []);
        const link = lk ? null : roomLink(r.ok, body, p.join.field, p.hosts ?? []);
        // the same join asked again, read the same way: a new token for the call under way (row k-call-reconnect)
        const renew = () =>
          api.call!(p.join.call, decl, args, {}).then(
            (again) => liveRoom(again.ok, again.ok ? again.body : null, p.hosts ?? []),
            () => null,
          );
        setRoom(lk ? { live: lk, renew } : link ? { link } : null);
      })
      .catch(() => live && setRoom(null));
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [p.join?.call, p.join?.field, (p.hosts ?? []).join(' '), key]);
  return [room, refused];
}

type Dispatch = (e: Parameters<typeof step>[1]) => void;

/** Camera preview and microphone meter; reports both results once, and "heard" when the level passes HEARD_LEVEL. */
/** The camera and microphone test before joining; the guest's page (row k-call-guests part 4) uses it too. */
export function DeviceCheck({ s, state, dispatch }: { s: (key: string, fallback?: string) => string; state: ReturnType<typeof step>; dispatch: Dispatch }) {
  const video = useRef<HTMLVideoElement>(null);
  const [level, setLevel] = useState(0);
  const testing = state.phase === 'check';
  // one test per mount (a retest remounts: `key` is the round); the streams live until the test step is left, and a
  // stream granted after that (a late answer, React's double mount in development) is stopped at once
  useEffect(() => {
    const md = typeof navigator !== 'undefined' ? navigator.mediaDevices : undefined;
    const streams: MediaStream[] = [];
    let live = true;
    let frame = 0;
    let audio: AudioContext | null = null;
    const ask = async (c: MediaStreamConstraints): Promise<[DeviceResult, MediaStream | null]> => {
      if (!md?.getUserMedia) return ['failed', null];
      try {
        const st = await md.getUserMedia(c);
        if (!live) {
          for (const t of st.getTracks()) t.stop();
          return ['failed', null];
        }
        streams.push(st);
        return ['ok', st];
      } catch (e) {
        return [deviceResult(e), null];
      }
    };
    (async () => {
      const [camera, cam] = await ask({ video: true });
      const [microphone, mic] = await ask({ audio: true });
      if (!live) return;
      if (cam && video.current) video.current.srcObject = cam;
      if (mic && typeof AudioContext !== 'undefined') {
        audio = new AudioContext();
        const an = audio.createAnalyser();
        an.fftSize = 512;
        audio.createMediaStreamSource(mic).connect(an);
        const buf = new Uint8Array(an.fftSize);
        const tick = () => {
          an.getByteTimeDomainData(buf);
          const l = levelOf(buf);
          setLevel(l);
          if (l >= HEARD_LEVEL) dispatch({ kind: 'heard' });
          frame = requestAnimationFrame(tick);
        };
        tick();
      }
      dispatch({ kind: 'tested', camera, microphone });
    })();
    return () => {
      live = false;
      cancelAnimationFrame(frame);
      void audio?.close();
      for (const st of streams) for (const t of st.getTracks()) t.stop();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const result = (r: DeviceResult | null) => (r === null ? s('video.testing', 'Testing...') : s(`video.result.${r}`, r));
  return (
    <div className="vc-check" aria-busy={testing || undefined}>
      <p>{s('video.check', 'Check your camera and microphone before joining.')}</p>
      <div className="vc-devices">
        <figure className="vc-camera" data-device="camera" data-result={state.camera ?? 'testing'}>
          <video ref={video} autoPlay muted playsInline aria-label={s('video.camera', 'Camera')} />
          <figcaption>
            {s('video.camera', 'Camera')}: {result(state.camera)}
          </figcaption>
        </figure>
        <div className="vc-mic" data-device="microphone" data-result={state.microphone ?? 'testing'} data-heard={state.heard || undefined}>
          <span>
            {s('video.microphone', 'Microphone')}: {result(state.microphone)}
          </span>
          <meter min={0} max={1} value={level} aria-label={s('video.level', 'Microphone level')} />
          {state.microphone === 'ok' && (
            <span>{state.heard ? s('video.heard', 'We can hear you.') : s('video.speak', 'Say a few words to test it.')}</span>
          )}
        </div>
      </div>
    </div>
  );
}
