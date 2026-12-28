// `video-call@1`, a LiveKit room joined in the page (row f-video-livekit): the server and the person's own token come
// from the join route, nothing else is sent anywhere. The client library is loaded only when a call starts, so pages
// without a call never fetch it. Remote cameras and voices are shown as they arrive; the person's own camera is shown
// muted, their own microphone is never played back. A lost line is joined again by itself, the token is renewed before
// it ends, and the same person joining from another device takes the call over (`reconnect.ts`, row k-call-reconnect). Only the animator gets "Share screen" (the join answer says so,
// and the token alone lets them publish a screen). It is mounted by the app frame's call dock (`dock.tsx`), so a page
// change keeps the call; only leaving and another call end it. Row k-call-whiteboard: the session's board lies under
// the call (`board-view.tsx`); the room's messages on the board's topic, which only the server sends (the call's tokens
// cannot), are passed to it, and each other person's camera is named "Person N", the name the animator chooses by.
// Row k-call-controls: the controls the join answer names (`controls.tsx`); raised hands come from the hand route's
// answers and the server's `hands` messages, and the microphone is asked again for noise reduction or a louder voice.
// What is behind the person (`background.ts`): a blur or one of the agency's pictures, on the camera track, kept
// through a camera change, the camera off and on, and a rejoin.
// Row k-call-guests: staff watching (a watcher's room) turn on no camera or microphone and get no controls, board or
// buttons but leaving; the people in the call are told while a watcher is there (the token's `role: watcher`
// attribute; a hidden watcher is not in the room's list at all), and a watcher is in no one's list of people.
import { useCallback, useEffect, useRef, useState } from 'react';
import { reportCall } from '@s4/runtime';
import { applyBackdrop, canBackdrop, NO_BACKDROP, offered, type Backdrop } from './background.ts';
import { CallBoard, type BoardApi } from './board-view.tsx';
import { CallChat, type ChatApi } from './chat-view.tsx';
import { CallAssistant, type AssistantApi } from './assistant-view.tsx';
import { noticeOf } from './chat.ts';
import { CallControls, captureOf, louder, NO_DEVICES, VOICE, type CallMedia, type CallPerson, type Devices, type HandApi, type Voice } from './controls.tsx';
import { handsOf, isWatcher, newerHands, type HandList, type LiveRoom } from './logic.ts';
import { createLine, goneOf, type Connection, type Gone, type Line, type LineControl } from './reconnect.ts';

/** A LiveKit connection: the room, to mute and share on. */
type LkConnection = Connection & { room: any };

export function LiveCall({
  room,
  renew,
  board,
  hand,
  chat,
  assistant,
  pictures,
  s,
  onLeft,
}: {
  room: LiveRoom;
  /** Asks the join route again: a new token (row k-call-reconnect). */
  renew: () => Promise<LiveRoom | null>;
  /** The session's board routes, when the call has a board. */
  board?: BoardApi;
  /** The session's hand route, when the call page has one. */
  hand?: HandApi;
  /** The session's chat routes, when the call page has a chat. */
  chat?: ChatApi;
  /** The session assistant's route, when the join answer offers it (f-ai-assistant). */
  assistant?: AssistantApi;
  /** The agency's background pictures by name (the brand's files), when it has some. */
  pictures?: Readonly<Record<string, string>>;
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
  // what a new connection starts with: the person's last choice, not the defaults (the chosen camera and microphone
  // included: '' is the browser's usual one)
  const want = useRef({ mic: true, cam: true, voice: VOICE, devices: NO_DEVICES as Devices, backdrop: NO_BACKDROP as Backdrop });
  const [backdrop, setBackdropShown] = useState<Backdrop>(NO_BACKDROP);
  // whether this browser can put a background behind the person: asked only when the person gets the control
  const [backdrops, setBackdrops] = useState(false);
  const wantsBackdrop = room.controls.includes('background');
  useEffect(() => {
    if (!wantsBackdrop) return;
    let on = true;
    void canBackdrop().then((ok) => on && setBackdrops(ok));
    return () => void (on = false);
  }, [wantsBackdrop]);
  const picturesRef = useRef(pictures);
  picturesRef.current = pictures;
  const [devices, setDevices] = useState<Devices>(NO_DEVICES);
  // a message about the camera or microphone (a string key), shown by the controls
  const [notice, setNotice] = useState<string | null>(null);
  // the page's own audio context for the louder microphone, made on the person's click
  const audio = useRef<AudioContext | null>(null);
  const [voice, setVoice] = useState<Voice>(VOICE);
  // the newest list of hands shown: an answer or message carrying an older version is dropped
  const [hands, setHandList] = useState<HandList>(room.hands);
  const takeHands = useCallback((next: HandList) => setHandList((shown) => newerHands(shown, next)), []);
  const [me, setMe] = useState<string | null>(null);
  const lkRef = useRef<any>(null);
  // one id per mounted call: a page change that remounted the room would show a new one (tests read it)
  const [mount] = useState(() => Math.random().toString(36).slice(2));
  // the board's messages from the call, and the people in it by the number the call shows them under
  const boardListeners = useRef(new Set<(bytes: Uint8Array) => void>());
  const onBoardData = useCallback((fn: (bytes: Uint8Array) => void) => {
    boardListeners.current.add(fn);
    return () => void boardListeners.current.delete(fn);
  }, []);
  // the call's notices of a new chat message (the chat reads itself again on each)
  const chatListeners = useRef(new Set<() => void>());
  const onChatNotice = useCallback((fn: () => void) => {
    chatListeners.current.add(fn);
    return () => void chatListeners.current.delete(fn);
  }, []);
  // back on the line after a loss: the notices sent meanwhile were missed, so the chat is read again at once rather
  // than at its next safety read
  const lastLink = useRef(link);
  useEffect(() => {
    if (lastLink.current === 'reconnecting' && link === 'joined') chatListeners.current.forEach((fn) => fn());
    lastLink.current = link;
  }, [link]);
  const numbers = useRef(new Map<string, number>());
  // the connections that are over (lost, left, failed): a late failure of one of them changes nothing shown
  const [ended] = useState(() => new WeakSet<object>());
  const [people, setPeople] = useState<CallPerson[]>([]);
  // staff watching the call now (shown to the people in it)
  const [watched, setWatched] = useState(false);
  useEffect(() => {
    let live = true;
    // one LiveKit room per connection: a rejoin starts a new one, the old one's cameras go
    const connect = async (rm: LiveRoom): Promise<LkConnection> => {
      const lk = await import('livekit-client');
      lkRef.current = lk;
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
      const listPeople = () => {
        const all = [...r.remoteParticipants.values()];
        setWatched(all.some(isWatcher));
        setPeople(
          all
            .filter((p: any) => !isWatcher(p))
            .map((p: any) => ({
              id: String(p.identity),
              label: personLabel(String(p.identity)),
              muted: p.isMicrophoneEnabled === false,
            })),
        );
      };
      r.on(lk.RoomEvent.TrackSubscribed, (t: any, _p: any, who: any) => show(t, who.identity, false));
      r.on(lk.RoomEvent.TrackUnsubscribed, (t: any) =>
        t.detach().forEach((el: Element) => (el.parentElement?.classList.contains('vc-tile') ? el.parentElement.remove() : el.remove())),
      );
      r.on(lk.RoomEvent.ParticipantConnected, listPeople);
      r.on(lk.RoomEvent.ParticipantDisconnected, listPeople);
      // a microphone turned off or on, a track come or gone: the panel shows who is muted
      for (const ev of [lk.RoomEvent.TrackMuted, lk.RoomEvent.TrackUnmuted, lk.RoomEvent.TrackPublished, lk.RoomEvent.TrackUnpublished, lk.RoomEvent.ParticipantAttributesChanged])
        r.on(ev, listPeople);
      // only the server's messages (no participant: the call's own tokens cannot send): the board's, the hands', the
      // chat's notices
      r.on(lk.RoomEvent.DataReceived, (bytes: Uint8Array, from: unknown, _kind: unknown, topic?: string) => {
        if (from) return;
        if (topic === 'board') boardListeners.current.forEach((fn) => fn(bytes));
        if (topic === 'chat' && noticeOf(bytes)) chatListeners.current.forEach((fn) => fn());
        if (topic === 'hands') {
          const h = handsOf(bytes);
          if (h && live) takeHands(h);
        }
      });
      // only the own camera: the own microphone played back would echo
      r.on(lk.RoomEvent.LocalTrackPublished, (pub: any, who: any) => pub.track?.kind === 'video' && show(pub.track, who.identity, true));
      r.on(lk.RoomEvent.LocalTrackUnpublished, (pub: any) => pub.track?.detach().forEach((el: Element) => el.remove()));
      // the same person joined from another device: LiveKit says so; anything else is a lost line
      r.on(lk.RoomEvent.Disconnected, (reason: unknown) => {
        ended.add(r);
        if (closing) return;
        grid.current?.replaceChildren();
        gone(goneOf(reason, lk.DisconnectReason.DUPLICATE_IDENTITY));
      });
      try {
        await r.connect(rm.url, rm.token);
        listPeople();
        if (live) setMe(String(r.localParticipant.identity));
        // a rejoin's join answer has the hands raised now (those raised or lowered while the line was lost included)
        if (live) takeHands(rm.hands);
      } catch (e) {
        closing = true;
        ended.add(r);
        void r.disconnect();
        throw e;
      }
      // a watcher's token publishes nothing: no device is asked for
      if (!rm.watcher) {
        void enable(r, 'audioinput', want.current.mic)
          // a new connection's microphone is a new track: louder again if it was
          .then(() => (want.current.voice.louder ? applyLouder(r, lk, true) : undefined))
          .catch(() => undefined);
        void enable(r, 'videoinput', want.current.cam).catch(() => undefined);
      }
      return {
        room: r,
        onGone: (fn) => void (gone = fn),
        hangUp: () => {
          closing = true;
          ended.add(r);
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
        // k-client-diagnostics: a call that could not be joined, or was lost for good, with the provider's code
        if (x.state === 'failed') reportCall(x.error, 'join');
        if (x.state === 'dropped') reportCall(x.error, 'rejoin');
        if (x.state !== 'joined') setSharing(false);
      },
    });
    line.current = l;
    l.join();
    return () => {
      live = false;
      line.current = null;
      l.leave();
      void audio.current?.close().catch(() => undefined);
      audio.current = null;
    };
    // the room of one call: a new token for it (a renewal) is the line's business, never a new mount
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const conn = () => (line.current?.current() as LkConnection | null)?.room;
  /** The microphone's capture settings: the voice and the chosen microphone, exactly (a preferred one is not kept by
   * the browser when other settings change); none: the browser's usual one. */
  const exactly = (id: string) => (id ? { deviceId: { exact: id } } : {});
  const micOptions = () => ({ ...captureOf(want.current.voice), ...exactly(want.current.devices.audioinput) });
  const camOptions = () => exactly(want.current.devices.videoinput);
  /** The microphone or camera turned on or off: on the chosen device, else the usual one (said: the chosen one could
   * not be used), else it stays off and the page says so (review rev8 #120: a busy device chosen while off). */
  const enable = async (r: any, kind: keyof Devices, on: boolean) => {
    const turn = () =>
      kind === 'audioinput' ? r.localParticipant.setMicrophoneEnabled(on, micOptions()) : r.localParticipant.setCameraEnabled(on, camOptions());
    // a camera that came on is a new track, or the old one again: what is behind the person goes on it
    const done = () => (kind === 'videoinput' && on ? backdropOn(r) : undefined);
    try {
      await turn();
      return done();
    } catch (e) {
      // a connection already gone (the line lost, a rejoin since) says nothing about the camera of the new one
      // (review rev8 #123)
      if (!on || ended.has(r)) throw e;
      setNotice('video.devices.usual');
      if (want.current.devices[kind]) {
        want.current.devices = { ...want.current.devices, [kind]: '' };
        setDevices(want.current.devices);
        try {
          // a muted track keeps the device it was asked for: the usual one, so that turning it on asks for that
          await trackOf(r, kind)?.setDeviceId('default');
          await turn();
          return done();
        } catch {
          // the usual one fails too: below
        }
      }
      // nothing to turn on: the page says off, as it is (unless a rejoin came meanwhile)
      if (ended.has(r)) throw e;
      setNotice('video.devices.none');
      if (kind === 'audioinput') (setMic(false), (want.current.mic = false));
      else (setCam(false), (want.current.cam = false));
      throw e;
    }
  };
  /** What the person chose to be behind them, on the camera track that is on: "as it is" too, which stops a picture
   * the track still carries from before the camera went off (review rev5 #128). One that cannot start is said, and
   * the camera goes as it is, which the control then shows (never a background claimed but not sent). */
  const backdropOn = (r: any) => {
    const b = want.current.backdrop;
    const t = trackOf(r, 'videoinput');
    if (!t || t.isMuted) return;
    return applyBackdrop(t, b, picturesRef.current).catch(async () => {
      if (want.current.backdrop !== b || ended.has(r)) return;
      want.current.backdrop = NO_BACKDROP;
      setBackdropShown(NO_BACKDROP);
      setNotice('video.background.failed');
      await applyBackdrop(t, NO_BACKDROP, picturesRef.current).catch(() => undefined);
    });
  };
  /** The microphone or camera track of the connection, if there is one. */
  const trackOf = (r: any, kind: keyof Devices) =>
    r.localParticipant.getTrackPublication(kind === 'audioinput' ? lkRef.current.Track.Source.Microphone : lkRef.current.Track.Source.Camera)?.track;
  /** The track asked again on the device `want` names ('' : the usual one), with the microphone's voice settings. */
  const restartOn = (r: any, kind: keyof Devices) => trackOf(r, kind)?.restartTrack(kind === 'audioinput' ? micOptions() : camOptions());
  const media: CallMedia = {
    switchDevice: async (kind, deviceId) => {
      const before = want.current.devices;
      want.current.devices = { ...before, [kind]: deviceId };
      const r = conn();
      // no track yet (the camera is off, the line is lost): the next one is made on this device
      if (!r || !lkRef.current || !trackOf(r, kind)) {
        setDevices(want.current.devices);
        return true;
      }
      setNotice(null);
      const track = trackOf(r, kind);
      try {
        // the usual one again: the track asked without a device (LiveKit's switch asks for the exact id given); while
        // off (muted), only noted for the next "on", so the camera and its light stay off (review rev8 #120)
        const usual = () => (track.isMuted ? track.setDeviceId('default') : restartOn(r, kind));
        const ok = deviceId ? await r.switchActiveDevice(kind, deviceId) : (await usual(), true);
        if (ok === false) throw new Error('device not taken');
        setDevices(want.current.devices);
        return true;
      } catch {
        // busy, gone or refused: back to the device before (LiveKit stopped the old track already)
        want.current.devices = before;
        await Promise.resolve(restartOn(r, kind)).catch(() => undefined);
        setDevices(before);
        return false;
      }
    },
    setVoice: async (v) => {
      const was = want.current.voice;
      want.current.voice = v;
      const r = conn();
      if (!r || !lkRef.current) return;
      if (v.louder !== was.louder) await applyLouder(r, lkRef.current, v.louder);
      // the microphone asked again with the new settings (a muted one gets them when it is turned on)
      const track = r.localParticipant.getTrackPublication(lkRef.current.Track.Source.Microphone)?.track;
      // on the chosen microphone: a restart naming no device would take the usual one
      if (track && v.noiseReduction !== was.noiseReduction) await track.restartTrack(micOptions()).catch(() => undefined);
    },
    setBackdrop: async (b) => {
      const before = want.current.backdrop;
      want.current.backdrop = b;
      setBackdropShown(b);
      const r = conn();
      const track = r && lkRef.current ? trackOf(r, 'videoinput') : null;
      // no camera on (off, not made yet, the line lost): it goes on when the camera does
      if (!track || track.isMuted) return true;
      try {
        await applyBackdrop(track, b, picturesRef.current);
        return true;
      } catch {
        // the processor could not start: the camera as it was
        want.current.backdrop = before;
        setBackdropShown(before);
        await applyBackdrop(track, before, picturesRef.current).catch(() => undefined);
        return false;
      }
    },
  };
  /** The louder microphone on (a gain stage on the microphone track, in the page's audio context) or off. */
  async function applyLouder(r: any, lk: any, on: boolean) {
    const track = r.localParticipant.getTrackPublication(lk.Track.Source.Microphone)?.track;
    if (!track) return;
    try {
      if (on) {
        audio.current ??= new AudioContext();
        await track.setAudioContext(audio.current);
        await track.setProcessor(louder());
      } else await track.stopProcessor();
    } catch {
      // a browser without Web Audio keeps the microphone as it is
    }
  }
  const leave = () => {
    line.current?.leave();
    onLeft();
  };
  // a message about the camera or microphone holds until the person tries again (review rev8 #123)
  const toggleMic = () => {
    setNotice(null);
    const next = !mic;
    setMic(next);
    want.current.mic = next;
    const r = conn();
    if (!r) return;
    void enable(r, 'audioinput', next)
      // a microphone made while the line was lost and muted is a new track: the louder stage goes on it too
      .then(() => {
        const t = next && want.current.voice.louder && lkRef.current && trackOf(r, 'audioinput');
        return t && !t.getProcessor?.() ? applyLouder(r, lkRef.current, true) : undefined;
      })
      .catch(() => undefined);
  };
  const toggleCam = () => {
    setNotice(null);
    const next = !cam;
    setCam(next);
    want.current.cam = next;
    const r = conn();
    if (r) void enable(r, 'videoinput', next).catch(() => undefined);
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
      {link === 'joined' && room.watcher && (
        <p className="vc-note" role="status" data-call-watching={room.shown ? 'shown' : 'hidden'}>
          {room.shown
            ? s('video.watch.watching_shown', 'You are watching. No one sees or hears you; the people in the call are told that staff is watching.')
            : s('video.watch.watching_hidden', 'You are watching. No one sees or hears you.')}
        </p>
      )}
      {link === 'joined' && !room.watcher && watched && (
        <p className="vc-note" role="status" data-call-watched>
          {s('video.watched', 'Staff is watching this call.')}
        </p>
      )}
      {link === 'joined' && (
        <CallControls
          controls={room.controls}
          animator={room.screenShare}
          me={me}
          hands={hands.hands}
          onHands={takeHands}
          people={people}
          hand={hand}
          media={media}
          voice={voice}
          onVoice={setVoice}
          devices={devices}
          backdrop={backdrop}
          backdrops={backdrops ? offered(room.backgrounds, pictures) : null}
          notice={notice && s(notice, NOTICES[notice])}
          s={s}
        />
      )}
      {board && <CallBoard api={board} s={s} people={people} onData={onBoardData} />}
      {chat && (link === 'joined' || state.state === 'reconnecting') && <CallChat api={chat} s={s} people={people} me={me} onNotice={onChatNotice} />}
      {/* mounted for the whole call, so its conversation outlives a lost line and a new try; shown once joined */}
      {assistant && <CallAssistant api={assistant} s={s} hidden={!(link === 'joined' || state.state === 'reconnecting')} />}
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
        {link === 'joined' && !room.watcher && (
          <>
            <button className="btn" type="button" aria-pressed={!mic} onClick={toggleMic}>
              {mic ? s('video.mute', 'Mute') : s('video.unmute', 'Unmute')}
            </button>
            <button className="btn" type="button" aria-pressed={!cam} onClick={toggleCam}>
              {cam ? s('video.camera_off', 'Turn the camera off') : s('video.camera_on', 'Turn the camera on')}
            </button>
            {room.screenShare && (
              <button className="btn" type="button" aria-pressed={sharing} data-call-share onClick={toggleShare}>
                {sharing ? s('video.share_stop', 'Stop sharing') : s('video.share_screen', 'Share screen')}
              </button>
            )}
          </>
        )}
        {(link === 'failed' || link === 'dropped') && (
          <button className="btn" type="button" onClick={() => line.current?.join()}>
            {s('video.try_again', 'Try again')}
          </button>
        )}
        {link === 'taken_over' && (
          <button className="btn" type="button" data-call-take-back onClick={() => line.current?.join()}>
            {s('video.join_here', 'Join here instead')}
          </button>
        )}
        <button type="button" className="btn primary" data-call-leave onClick={leave}>
          {room.watcher ? s('video.watch.stop', 'Stop watching') : s('video.leave', 'Leave the call')}
        </button>
      </div>
    </div>
  );
}


/** The camera and microphone messages, by string key, with their English text. */
const NOTICES: Record<string, string> = {
  'video.devices.usual': 'That camera or microphone could not be used; the usual one is on.',
  'video.devices.none': 'The camera or microphone could not be turned on.',
  'video.background.failed': 'The background could not be changed.',
};
