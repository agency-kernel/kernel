// `video-call@1`, a LiveKit room joined in the page (row f-video-livekit): the server and the person's own token come
// from the join route, nothing else is sent anywhere. The client library is loaded only when a call starts, so pages
// without a call never fetch it. Remote cameras and voices are shown as they arrive; the person's own camera is shown
// muted, their own microphone is never played back. Only the animator gets "Share screen" (the join answer says so,
// and the token alone lets them publish a screen). It is mounted by the app frame's call dock (`dock.tsx`), so a page
// change keeps the call; leaving, a dropped line and another call disconnect it.
import { useEffect, useRef, useState } from 'react';
import type { LiveRoom } from './logic.ts';

type Link = 'joining' | 'joined' | 'failed' | 'dropped';

export function LiveCall({ room, s, onLeft }: { room: LiveRoom; s: (key: string, fallback?: string) => string; onLeft: () => void }) {
  const grid = useRef<HTMLDivElement>(null);
  const call = useRef<any>(null);
  const [link, setLink] = useState<Link>('joining');
  const [mic, setMic] = useState(true);
  const [cam, setCam] = useState(true);
  const [sharing, setSharing] = useState(false);
  const [round, setRound] = useState(0);
  // one id per mounted call: a page change that remounted the room would show a new one (tests read it)
  const [mount] = useState(() => Math.random().toString(36).slice(2));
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
    <div className="vc-live" data-call-live={link} data-call-mount={mount}>
      <div className="vc-grid" ref={grid} aria-label={s('video.people', 'People in the call')} />
      <p role="status">
        {link === 'joining' && s('video.joining', 'Joining the call...')}
        {link === 'failed' && s('video.join_failed', 'The call could not be joined.')}
        {link === 'dropped' && s('video.dropped', 'The call was cut off.')}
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
          <button type="button" onClick={() => setRound((n) => n + 1)}>
            {s('video.try_again', 'Try again')}
          </button>
        )}
        <button type="button" className="primary" data-call-leave onClick={leave}>
          {s('video.leave', 'Leave the call')}
        </button>
      </div>
    </div>
  );
}
