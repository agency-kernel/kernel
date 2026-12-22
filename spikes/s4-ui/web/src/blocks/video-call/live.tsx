// `video-call@1`, a LiveKit room joined in the page (row f-video-livekit): the server and the person's own token come
// from the join route, nothing else is sent anywhere. The client library is loaded only when a call starts, so pages
// without a call never fetch it. Remote cameras and voices are shown as they arrive; the person's own camera is shown
// muted, their own microphone is never played back. Only the animator gets "Share screen" (the join answer says so,
// and the token alone lets them publish a screen). Leaving, a dropped line and leaving the page all disconnect.
import { useEffect, useRef, useState } from 'react';
import type { RenderCtx } from '@s4/runtime/host';
import type { LiveRoom } from './logic.ts';

type Link = 'joining' | 'joined' | 'failed' | 'dropped';

export function LiveCall({ room, ctx, onLeft }: { room: LiveRoom; ctx: RenderCtx; onLeft: () => void }) {
  const grid = useRef<HTMLDivElement>(null);
  const call = useRef<any>(null);
  const [link, setLink] = useState<Link>('joining');
  const [mic, setMic] = useState(true);
  const [cam, setCam] = useState(true);
  const [sharing, setSharing] = useState(false);
  const [round, setRound] = useState(0);
  useEffect(() => {
    let live = true;
    let r: any = null;
    setLink('joining');
    (async () => {
      try {
        const lk = await import('livekit-client');
        if (!live) return;
        r = new lk.Room({ adaptiveStream: true, dynacast: true });
        call.current = r;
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
        r.on(lk.RoomEvent.Disconnected, () => live && setLink((l) => (l === 'joined' ? 'dropped' : l)));
        await r.connect(room.url, room.token);
        if (!live) return void r.disconnect();
        setLink('joined');
        await r.localParticipant.enableCameraAndMicrophone().catch(() => undefined);
      } catch {
        if (live) setLink('failed');
      }
    })();
    return () => {
      live = false;
      call.current = null;
      void r?.disconnect();
      grid.current?.replaceChildren();
    };
  }, [room.url, room.token, round]);
  const leave = () => {
    void call.current?.disconnect();
    onLeft();
  };
  const toggleMic = () => {
    const next = !mic;
    setMic(next);
    void call.current?.localParticipant.setMicrophoneEnabled(next);
  };
  const toggleCam = () => {
    const next = !cam;
    setCam(next);
    void call.current?.localParticipant.setCameraEnabled(next);
  };
  const toggleShare = () => {
    const next = !sharing;
    void call.current?.localParticipant
      .setScreenShareEnabled(next)
      .then(() => setSharing(next))
      .catch(() => setSharing(false));
  };
  return (
    <div className="vc-live" data-call-live={link}>
      <div className="vc-grid" ref={grid} aria-label={ctx.s('video.people', 'People in the call')} />
      <p role="status">
        {link === 'joining' && ctx.s('video.joining', 'Joining the call...')}
        {link === 'failed' && ctx.s('video.join_failed', 'The call could not be joined.')}
        {link === 'dropped' && ctx.s('video.dropped', 'The call was cut off.')}
      </p>
      <div className="vc-actions">
        {link === 'joined' && (
          <>
            <button type="button" aria-pressed={!mic} onClick={toggleMic}>
              {mic ? ctx.s('video.mute', 'Mute') : ctx.s('video.unmute', 'Unmute')}
            </button>
            <button type="button" aria-pressed={!cam} onClick={toggleCam}>
              {cam ? ctx.s('video.camera_off', 'Turn the camera off') : ctx.s('video.camera_on', 'Turn the camera on')}
            </button>
            {room.screenShare && (
              <button type="button" aria-pressed={sharing} data-call-share onClick={toggleShare}>
                {sharing ? ctx.s('video.share_stop', 'Stop sharing') : ctx.s('video.share_screen', 'Share screen')}
              </button>
            )}
          </>
        )}
        {(link === 'failed' || link === 'dropped') && (
          <button type="button" onClick={() => setRound((n) => n + 1)}>
            {ctx.s('video.try_again', 'Try again')}
          </button>
        )}
        <button type="button" className="primary" data-call-leave onClick={leave}>
          {ctx.s('video.leave', 'Leave the call')}
        </button>
      </div>
    </div>
  );
}
