// `video-call@1`, a LiveKit room joined in the page (row f-video-livekit): the server and the person's own token come
// from the join route, nothing else is sent anywhere. The client library is loaded only when a call starts, so pages
// without a call never fetch it. Remote cameras and voices are shown as they arrive; the person's own camera is shown
// muted, their own microphone is never played back. A lost line is joined again by itself, the token is renewed before
// it ends, and the same person joining from another device takes the call over (`reconnect.ts`, row k-call-reconnect). Only the animator gets "Share screen" (the join answer says so,
// and the token alone lets them publish a screen). It is mounted by the app frame's call dock (`dock.tsx`), so a page
// change keeps the call; only leaving and another call end it. Row k-call-whiteboard: the session's board lies under
// the call (`board-view.tsx`); the room's messages on the board's topic, which only the server sends (the call's tokens
// cannot), are passed to it, and each other person's camera is named "Person N", the name the animator chooses by.
import { useCallback, useEffect, useRef, useState } from 'react';
import { CallBoard, type BoardApi, type Person } from './board-view.tsx';
import type { LiveRoom } from './logic.ts';
import { createLine, goneOf, type Connection, type Gone, type Line, type LineControl } from './reconnect.ts';

/** A LiveKit connection: the room, to mute and share on. */
type LkConnection = Connection & { room: any };

export function LiveCall({
  room,
  renew,
  board,
  s,
  onLeft,
}: {
  room: LiveRoom;
  /** Asks the join route again: a new token (row k-call-reconnect). */
  renew: () => Promise<LiveRoom | null>;
  /** The session's board routes, when the call has a board. */
  board?: BoardApi;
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
  // the board's messages from the call, and the people in it by the number the call shows them under
  const boardListeners = useRef(new Set<(bytes: Uint8Array) => void>());
  const onBoardData = useCallback((fn: (bytes: Uint8Array) => void) => {
    boardListeners.current.add(fn);
    return () => void boardListeners.current.delete(fn);
  }, []);
  const numbers = useRef(new Map<string, number>());
  const [people, setPeople] = useState<Person[]>([]);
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
        if (own || track.kind !== 'video') return void grid.current?.append(el);
        // another person's camera, under the name the board's "let draw" uses (the call has no names: only ids)
        const tile = document.createElement('figure');
        tile.className = 'vc-tile';
        tile.dataset.participant = who;
        const name = document.createElement('figcaption');
        name.textContent = personLabel(who);
        tile.append(el, name);
        grid.current?.append(tile);
      };
      const personLabel = (who: string) => {
        if (!numbers.current.has(who)) numbers.current.set(who, numbers.current.size + 1);
        return s('video.person', 'Person {n}').replace('{n}', String(numbers.current.get(who)));
      };
      const listPeople = () =>
        setPeople([...r.remoteParticipants.values()].map((p: any) => ({ id: String(p.identity), label: personLabel(String(p.identity)) })));
      r.on(lk.RoomEvent.TrackSubscribed, (t: any, _p: any, who: any) => show(t, who.identity, false));
      r.on(lk.RoomEvent.TrackUnsubscribed, (t: any) =>
        t.detach().forEach((el: Element) => (el.parentElement?.classList.contains('vc-tile') ? el.parentElement.remove() : el.remove())),
      );
      r.on(lk.RoomEvent.ParticipantConnected, listPeople);
      r.on(lk.RoomEvent.ParticipantDisconnected, listPeople);
      // only the server's messages (no participant: the call's own tokens cannot send), on the board's topic
      r.on(lk.RoomEvent.DataReceived, (bytes: Uint8Array, from: unknown, _kind: unknown, topic?: string) => {
        if (from || topic !== 'board') return;
        boardListeners.current.forEach((fn) => fn(bytes));
      });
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
        listPeople();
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
      {board && <CallBoard api={board} s={s} people={people} onData={onBoardData} />}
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
