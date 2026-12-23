// `video-call@1`, a LiveKit room joined in the page (row f-video-livekit): the server and the person's own token come
// from the join route, nothing else is sent anywhere. The client library is loaded only when a call starts, so pages
// without a call never fetch it. Remote cameras and voices are shown as they arrive; the person's own camera is shown
// muted, their own microphone is never played back. A lost line is joined again by itself, the token is renewed before
// it ends, and the same person joining from another device takes the call over (`reconnect.ts`, row k-call-reconnect). Only the animator gets "Share screen" (the join answer says so,
// and the token alone lets them publish a screen). It is mounted by the app frame's call dock (`dock.tsx`), so a page
// change keeps the call; only leaving and another call end it.
import { useEffect, useRef, useState } from 'react';
import type { LiveRoom } from './logic.ts';
import { createLine, goneOf, type Connection, type Gone, type Line, type LineControl } from './reconnect.ts';

/** A LiveKit connection: the room, to mute and share on. */
type LkConnection = Connection & { room: any };

export function LiveCall({
  room,
  renew,
  s,
  onLeft,
}: {
  room: LiveRoom;
  /** Asks the join route again: a new token (row k-call-reconnect). */
  renew: () => Promise<LiveRoom | null>;
  s: (key: string, fallback?: string) => string;
  onLeft: () => void;
}) {
  const grid = useRef<HTMLDivElement>(null);
  const line = useRef<LineControl | null>(null);
  const [state, setState] = useState<Line>({ state: 'joining' });
  const link = state.state;
  const [mic, setMic] = useState(true);
  const [cam, setCam] = useState(true);
  const [sharing, setSharing] = useState(false);
  // what a new connection starts with: the person's last choice, not the defaults
  const want = useRef({ mic: true, cam: true });
  // one id per mounted call: a page change that remounted the room would show a new one (tests read it)
  const [mount] = useState(() => Math.random().toString(36).slice(2));
  useEffect(() => {
    let live = true;
    // one LiveKit room per connection: a rejoin starts a new one, the old one's cameras go
    const connect = async (rm: LiveRoom): Promise<LkConnection> => {
      const lk = await import('livekit-client');
      const r = new lk.Room({ adaptiveStream: true, dynacast: true });
      let gone: (why: Gone) => void = () => undefined;
      let closing = false;
      const show = (track: any, who: string, own: boolean) => {
        const el: HTMLMediaElement = track.attach();
        el.dataset.participant = who;
        el.dataset.kind = track.kind;
        if (own) el.dataset.own = 'true';
        grid.current?.append(el);
      };
      r.on(lk.RoomEvent.TrackSubscribed, (t: any, _p: any, who: any) => show(t, who.identity, false));
      r.on(lk.RoomEvent.TrackUnsubscribed, (t: any) => t.detach().forEach((el: Element) => el.remove()));
      // only the own camera: the own microphone played back would echo
      r.on(lk.RoomEvent.LocalTrackPublished, (pub: any, who: any) => pub.track?.kind === 'video' && show(pub.track, who.identity, true));
      r.on(lk.RoomEvent.LocalTrackUnpublished, (pub: any) => pub.track?.detach().forEach((el: Element) => el.remove()));
      // the same person joined from another device: LiveKit says so; anything else is a lost line
      r.on(lk.RoomEvent.Disconnected, (reason: unknown) => {
        if (closing) return;
        grid.current?.replaceChildren();
        gone(goneOf(reason, lk.DisconnectReason.DUPLICATE_IDENTITY));
      });
      try {
        await r.connect(rm.url, rm.token);
      } catch (e) {
        closing = true;
        void r.disconnect();
        throw e;
      }
      void r.localParticipant.setMicrophoneEnabled(want.current.mic).catch(() => undefined);
      void r.localParticipant.setCameraEnabled(want.current.cam).catch(() => undefined);
      return {
        room: r,
        onGone: (fn) => void (gone = fn),
        hangUp: () => {
          closing = true;
          void r.disconnect();
          grid.current?.replaceChildren();
        },
      };
    };
    const l = createLine({
      room,
      connect,
      renew,
      onLine: (x) => {
        if (!live) return;
        setState(x);
        if (x.state !== 'joined') setSharing(false);
      },
    });
    line.current = l;
    l.join();
    return () => {
      live = false;
      line.current = null;
      l.leave();
    };
    // the room of one call: a new token for it (a renewal) is the line's business, never a new mount
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const conn = () => (line.current?.current() as LkConnection | null)?.room;
  const leave = () => {
    line.current?.leave();
    onLeft();
  };
  const toggleMic = () => {
    const next = !mic;
    setMic(next);
    want.current.mic = next;
    void conn()?.localParticipant.setMicrophoneEnabled(next);
  };
  const toggleCam = () => {
    const next = !cam;
    setCam(next);
    want.current.cam = next;
    void conn()?.localParticipant.setCameraEnabled(next);
  };
  const toggleShare = () => {
    const next = !sharing;
    void conn()?.localParticipant
      .setScreenShareEnabled(next)
      .then(() => setSharing(next))
      .catch(() => setSharing(false));
  };
  return (
    <div className="vc-live" data-call-live={link} data-call-mount={mount} data-call-attempt={state.state === 'reconnecting' ? state.attempt : undefined}>
      <div className="vc-grid" ref={grid} aria-label={s('video.people', 'People in the call')} />
      <p role="status">
        {link === 'joining' && s('video.joining', 'Joining the call...')}
        {link === 'failed' && s('video.join_failed', 'The call could not be joined.')}
        {link === 'dropped' && s('video.dropped', 'The call was cut off.')}
        {state.state === 'reconnecting' &&
          s('video.reconnecting', 'The line was lost. Joining again ({attempt} of {of})...')
            .replace('{attempt}', String(state.attempt))
            .replace('{of}', String(state.of))}
        {link === 'taken_over' && s('video.taken_over', 'This call goes on on another device.')}
      </p>
      <div className="vc-actions">
        {link === 'joined' && (
          <>
            <button type="button" aria-pressed={!mic} onClick={toggleMic}>
              {mic ? s('video.mute', 'Mute') : s('video.unmute', 'Unmute')}
            </button>
            <button type="button" aria-pressed={!cam} onClick={toggleCam}>
              {cam ? s('video.camera_off', 'Turn the camera off') : s('video.camera_on', 'Turn the camera on')}
            </button>
            {room.screenShare && (
              <button type="button" aria-pressed={sharing} data-call-share onClick={toggleShare}>
                {sharing ? s('video.share_stop', 'Stop sharing') : s('video.share_screen', 'Share screen')}
              </button>
            )}
          </>
        )}
        {(link === 'failed' || link === 'dropped') && (
          <button type="button" onClick={() => line.current?.join()}>
            {s('video.try_again', 'Try again')}
          </button>
        )}
        {link === 'taken_over' && (
          <button type="button" data-call-take-back onClick={() => line.current?.join()}>
            {s('video.join_here', 'Join here instead')}
          </button>
        )}
        <button type="button" className="primary" data-call-leave onClick={leave}>
          {s('video.leave', 'Leave the call')}
        </button>
      </div>
    </div>
  );
}
