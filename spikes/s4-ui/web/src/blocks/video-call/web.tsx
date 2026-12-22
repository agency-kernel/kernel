// `video-call@1` on the web: the call page of one session. First the device test: the camera's own preview and a
// microphone level meter, each device asked separately so one refusal still tests the other; the streams never leave
// the browser and are stopped before joining (the room needs the devices) and when the page goes. Then the join
// button, only with a room the join route gave and the block's hosts allow: a room link opens in its own window
// (`noopener`: it cannot reach this page), a LiveKit room is joined in the page with the person's own token
// (`live.tsx`). After leaving, the report prompt.
import { useEffect, useReducer, useRef, useState } from 'react';
import type { RecordsApi } from '@s4/runtime';
import { evalArgs } from '@s4/runtime';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import { deviceResult, HEARD_LEVEL, levelOf, liveRoom, roomLink, START, step, type DeviceResult, type LiveRoom } from './logic.ts';
import { LiveCall } from './live.tsx';
import './styles.css';

export function VideoCall({ node, ctx }: NodeProps) {
  const p = node.props;
  const [s, dispatch] = useReducer(step, START);
  const room = useRoom(p, ctx);
  const link = room && room.link;
  const title: string = p.title ?? ctx.s('video.title', 'Video call');
  const join = () => {
    if (!room) return;
    if (room.link) window.open(room.link, '_blank', 'noopener,noreferrer');
    dispatch({ kind: 'join' });
  };
  return (
    <section className="block video-call" data-node={node.id} data-phase={s.phase} aria-label={title}>
      <h2>{title}</h2>
      {(s.phase === 'check' || s.phase === 'ready') && <DeviceCheck key={s.round} ctx={ctx} state={s} dispatch={dispatch} />}
      {s.phase === 'ready' && (
        <div className="vc-actions">
          <button type="button" onClick={() => dispatch({ kind: 'retest' })}>
            {ctx.s('video.retest', 'Test again')}
          </button>
          {room ? (
            <button type="button" className="primary" data-call-join onClick={join}>
              {ctx.s('video.join', 'Join the call')}
            </button>
          ) : (
            <p className="vc-note" role="status" data-call-link={room === null ? 'none' : 'pending'}>
              {room === null ? ctx.s('video.unavailable', 'The call is not available to you right now.') : ctx.s('video.loading', 'Getting the call ready...')}
            </p>
          )}
        </div>
      )}
      {s.phase === 'in_call' && room?.live && <LiveCall room={room.live} ctx={ctx} onLeft={() => dispatch({ kind: 'hang_up' })} />}
      {s.phase === 'in_call' && !room?.live && (
        <div className="vc-actions">
          <p role="status">{ctx.s('video.in_call', 'The call is in its own window.')}</p>
          <button type="button" className="primary" onClick={() => dispatch({ kind: 'hang_up' })}>
            {ctx.s('video.hang_up', 'I have left the call')}
          </button>
        </div>
      )}
      {s.phase === 'after' && (
        <div className="vc-actions" data-call-report>
          <p role="status">{ctx.s('video.over', 'The call is over.')}</p>
          {p.after_call && (
            <>
              <p>{ctx.s('video.report_prompt', 'How did it go? Write it down while it is fresh.')}</p>
              <button type="button" className="primary" onClick={() => ctx.navigate(p.after_call.route, evalArgs(p.after_call.args, ctx.scope))}>
                {p.after_call.label}
              </button>
            </>
          )}
          {room && (
            <button type="button" onClick={() => (link && window.open(link, '_blank', 'noopener,noreferrer'), dispatch({ kind: 'rejoin' }))}>
              {ctx.s('video.rejoin', 'Join again')}
            </button>
          )}
        </div>
      )}
    </section>
  );
}

/** The room to join: a link to open or a LiveKit room to join in the page; undefined while the join route has not
 * answered, null when it offered nothing this page may use. */
type JoinRoom = { link: string; live?: undefined } | { link?: undefined; live: LiveRoom };

function useRoom(p: any, ctx: RenderCtx): JoinRoom | null | undefined {
  const [room, setRoom] = useState<JoinRoom | null | undefined>(undefined);
  const args = evalArgs(p.join?.args, ctx.scope);
  const key = JSON.stringify(args);
  useEffect(() => {
    setRoom(undefined);
    const decl = ctx.doc.calls?.[p.join?.call];
    const api = ctx.api as Partial<RecordsApi>;
    if (!decl || typeof api.call !== 'function') return setRoom(null);
    let live = true;
    api
      .call(p.join.call, decl, args, {})
      .then((r) => {
        if (!live) return;
        const body = r.ok ? r.body : null;
        const lk = liveRoom(r.ok, body, p.hosts ?? []);
        const link = lk ? null : roomLink(r.ok, body, p.join.field, p.hosts ?? []);
        setRoom(lk ? { live: lk } : link ? { link } : null);
      })
      .catch(() => live && setRoom(null));
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [p.join?.call, p.join?.field, (p.hosts ?? []).join(' '), key]);
  return room;
}

type Dispatch = (e: Parameters<typeof step>[1]) => void;

/** Camera preview and microphone meter; reports both results once, and "heard" when the level passes HEARD_LEVEL. */
function DeviceCheck({ ctx, state, dispatch }: { ctx: RenderCtx; state: ReturnType<typeof step>; dispatch: Dispatch }) {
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
  const result = (r: DeviceResult | null) => (r === null ? ctx.s('video.testing', 'Testing...') : ctx.s(`video.result.${r}`, r));
  return (
    <div className="vc-check" aria-busy={testing || undefined}>
      <p>{ctx.s('video.check', 'Check your camera and microphone before joining.')}</p>
      <div className="vc-devices">
        <figure className="vc-camera" data-device="camera" data-result={state.camera ?? 'testing'}>
          <video ref={video} autoPlay muted playsInline aria-label={ctx.s('video.camera', 'Camera')} />
          <figcaption>
            {ctx.s('video.camera', 'Camera')}: {result(state.camera)}
          </figcaption>
        </figure>
        <div className="vc-mic" data-device="microphone" data-result={state.microphone ?? 'testing'} data-heard={state.heard || undefined}>
          <span>
            {ctx.s('video.microphone', 'Microphone')}: {result(state.microphone)}
          </span>
          <meter min={0} max={1} value={level} aria-label={ctx.s('video.level', 'Microphone level')} />
          {state.microphone === 'ok' && (
            <span>{state.heard ? ctx.s('video.heard', 'We can hear you.') : ctx.s('video.speak', 'Say a few words to test it.')}</span>
          )}
        </div>
      </div>
    </div>
  );
}
