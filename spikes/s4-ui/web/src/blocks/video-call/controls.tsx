// The call's own controls (row k-call-controls), shown in the call (`live.tsx`) only as the join answer names them:
// raise a hand, the people panel (who is here, raised hands, microphones off), the choice of camera and microphone,
// noise reduction (on at first, as LiveKit asks the browser: noise suppression and voice isolation; it can be turned
// off) and a louder microphone (a gain stage on the microphone's sound, in the page). Echo cancellation and the
// browser's automatic gain stay on. A hand goes through the server (the call's tokens cannot send to the room): its
// answer, and the call's `hands` message, are the hands shown. The animator lowers anyone's hand from the panel.
// The background (blur or one of the agency's pictures, `background.ts`) is offered only where the browser can make it.
import { useEffect, useState } from 'react';
import { backdropOf, backdropValue, type Backdrop } from './background.ts';
import type { CallAnswer } from './board-view.tsx';
import { handList, type Control, type HandList } from './logic.ts';

/** The session's hand route: `up` raises or lowers; `party`, another's hand (the animator lowers it). */
export type HandApi = (up: boolean, party?: string) => Promise<CallAnswer>;

/** A person in the call as the panel shows them: their id (the call's identity), how the call names them, whether
 * their microphone is off. */
export type CallPerson = { id: string; label: string; muted: boolean };

/** What the microphone is asked for: noise reduction (the browser's noise suppression and voice isolation) and a
 * louder microphone (its sound made `LOUDER` times stronger in the page). */
export type Voice = { noiseReduction: boolean; louder: boolean };
export const VOICE: Voice = { noiseReduction: true, louder: false };
export const LOUDER = 2;

/** The browser's capture settings for a voice: echo cancellation and automatic gain always. */
export function captureOf(v: Voice) {
  return { echoCancellation: true, autoGainControl: true, noiseSuppression: v.noiseReduction, voiceIsolation: v.noiseReduction };
}

/** A LiveKit audio processor that makes the microphone `gain` times louder (Web Audio: source, gain, destination). */
export function louder(gain = LOUDER) {
  let nodes: AudioNode[] = [];
  const p = {
    name: 'louder',
    processedTrack: undefined as MediaStreamTrack | undefined,
    async init({ track, audioContext }: { track: MediaStreamTrack; audioContext: AudioContext }) {
      const src = audioContext.createMediaStreamSource(new MediaStream([track]));
      const g = audioContext.createGain();
      g.gain.value = gain;
      const dst = audioContext.createMediaStreamDestination();
      src.connect(g);
      g.connect(dst);
      nodes = [src, g];
      p.processedTrack = dst.stream.getAudioTracks()[0];
    },
    async restart(opts: { track: MediaStreamTrack; audioContext: AudioContext }) {
      await p.destroy();
      await p.init(opts);
    },
    async destroy() {
      nodes.forEach((n) => n.disconnect());
      nodes = [];
      p.processedTrack?.stop();
      p.processedTrack = undefined;
    },
  };
  return p;
}

/** The camera and microphone chosen ('' : the browser's usual one). */
export type Devices = { audioinput: string; videoinput: string };
export const NO_DEVICES: Devices = { audioinput: '', videoinput: '' };

/** The call's media, as `live.tsx` gives it: another camera or microphone (false: it could not be used, the one
 * before is back), and the microphone asked again. */
export type CallMedia = {
  switchDevice(kind: keyof Devices, deviceId: string): Promise<boolean>;
  setVoice(v: Voice): Promise<unknown>;
  /** What is behind the person (false: it could not be put, the camera is as it was). */
  setBackdrop(b: Backdrop): Promise<boolean>;
};

/** The hands of an answer of the hand route (`{hands: [...], version}`), or null. */
export function handsAnswer(r: CallAnswer): HandList | null {
  if (!r.ok || !r.body || typeof r.body !== 'object') return null;
  const b = r.body as Record<string, unknown>;
  return handList(b.version, b.hands);
}

/** Times a hand is asked again when another person's hand was written at the same moment (`write.contended`). */
export const HAND_TRIES = 3;

function useDevices(kind: 'videoinput' | 'audioinput', on: boolean): MediaDeviceInfo[] {
  const [list, setList] = useState<MediaDeviceInfo[]>([]);
  useEffect(() => {
    const md = navigator.mediaDevices;
    if (!on || !md?.enumerateDevices) return;
    let live = true;
    const read = () =>
      void md.enumerateDevices().then(
        (all) => live && setList(all.filter((d) => d.kind === kind && d.deviceId)),
        () => undefined,
      );
    read();
    md.addEventListener?.('devicechange', read);
    return () => {
      live = false;
      md.removeEventListener?.('devicechange', read);
    };
  }, [kind, on]);
  return list;
}

export function CallControls({
  controls,
  animator,
  me,
  hands,
  onHands,
  people,
  hand,
  media,
  voice,
  onVoice,
  devices,
  backdrop,
  backdrops,
  notice,
  s,
}: {
  controls: readonly Control[];
  animator: boolean;
  /** This person's id in the call (null before the call is joined). */
  me: string | null;
  hands: readonly string[];
  onHands: (h: HandList) => void;
  people: readonly CallPerson[];
  hand?: HandApi;
  media: CallMedia | null;
  voice: Voice;
  onVoice: (v: Voice) => void;
  /** The camera and microphone in use: the lists show them, after a rejoin too. */
  devices: Devices;
  /** What is behind the person now. */
  backdrop: Backdrop;
  /** The agency's pictures offered (names), or null when this browser cannot put anything behind the person. */
  backdrops: readonly string[] | null;
  /** A message from the call about the camera or microphone (turning one on failed), or none. */
  notice?: string | null;
  s: (key: string, fallback?: string) => string;
}) {
  const has = (c: Control) => controls.includes(c);
  const [refused, setRefused] = useState<string | null>(null);
  const cameras = useDevices('videoinput', has('devices'));
  const mics = useDevices('audioinput', has('devices'));
  const choose = (kind: keyof Devices, id: string) =>
    void media?.switchDevice(kind, id).then((ok) =>
      setRefused(ok ? null : s('video.devices.failed', 'That camera or microphone could not be used; the one before is back.')),
    );
  const send = (up: boolean, party?: string, tries = 1) => {
    if (!hand) return;
    void hand(up, party).then(
      (r) => {
        const h = handsAnswer(r);
        if (h) (setRefused(null), onHands(h));
        // many hands at the same moment: the server gave up on this one, ask again
        else if (!r.ok && r.errors[0]?.code === 'write.contended' && tries < HAND_TRIES) send(up, party, tries + 1);
        else if (!r.ok) setRefused(s(`reason.${r.errors[0]?.code}`, s('video.hand.refused', 'The hand was not taken.')));
      },
      () => setRefused(s('video.hand.refused', 'The hand was not taken.')),
    );
  };
  const mine = me !== null && hands.includes(me);
  const voiceOf = (v: Voice) => {
    onVoice(v);
    void media?.setVoice(v);
  };
  const chooseBackdrop = (b: Backdrop) =>
    void media?.setBackdrop(b).then((ok) => setRefused(ok ? null : s('video.background.failed', 'The background could not be changed.')));
  // the background only where the browser can make it
  const shown = controls.filter((c) => c !== 'background' || backdrops !== null);
  if (!shown.length) return null;
  return (
    <section className="vc-controls" aria-label={s('video.controls', 'Call controls')} data-call-controls={shown.join(' ')}>
      {(refused ?? notice) && <p role="alert">{refused ?? notice}</p>}
      {has('raise_hand') && hand && (
        <button className="btn" type="button" aria-pressed={mine} data-call-hand onClick={() => send(!mine)}>
          {mine ? s('video.hand.lower', 'Lower hand') : s('video.hand.raise', 'Raise hand')}
        </button>
      )}
      {!has('people') && hands.length > 0 && (
        <p data-hands-count>{s('video.hands.count', 'Hands raised: {n}').replace('{n}', String(hands.length))}</p>
      )}
      {has('devices') && (
        <div className="vc-devices">
          <label>
            {s('video.devices.camera', 'Camera')}
            <select
              aria-label={s('video.devices.camera', 'Camera')}
              value={devices.videoinput}
              onChange={(e) => choose('videoinput', e.target.value)}
            >
              <option value="">{s('video.devices.default', 'The usual one')}</option>
              {cameras.map((d, i) => (
                <option key={d.deviceId} value={d.deviceId}>
                  {d.label || `${s('video.devices.camera', 'Camera')} ${i + 1}`}
                </option>
              ))}
            </select>
          </label>
          <label>
            {s('video.devices.microphone', 'Microphone')}
            <select
              aria-label={s('video.devices.microphone', 'Microphone')}
              value={devices.audioinput}
              onChange={(e) => choose('audioinput', e.target.value)}
            >
              <option value="">{s('video.devices.default', 'The usual one')}</option>
              {mics.map((d, i) => (
                <option key={d.deviceId} value={d.deviceId}>
                  {d.label || `${s('video.devices.microphone', 'Microphone')} ${i + 1}`}
                </option>
              ))}
            </select>
          </label>
        </div>
      )}
      {has('noise_reduction') && (
        <label className="vc-voice">
          <input type="checkbox" checked={voice.noiseReduction} onChange={(e) => voiceOf({ ...voice, noiseReduction: e.target.checked })} />
          {s('video.voice.noise', 'Reduce background noise')}
        </label>
      )}
      {has('mic_boost') && (
        <label className="vc-voice">
          <input type="checkbox" checked={voice.louder} onChange={(e) => voiceOf({ ...voice, louder: e.target.checked })} />
          {s('video.voice.louder', 'Make my microphone louder')}
        </label>
      )}
      {has('background') && backdrops !== null && (
        <label className="vc-background">
          {s('video.background.label', 'Background')}
          <select
            aria-label={s('video.background.label', 'Background')}
            value={backdropValue(backdrop)}
            onChange={(e) => chooseBackdrop(backdropOf(e.target.value))}
          >
            <option value="none">{s('video.background.none', 'As it is')}</option>
            <option value="blur">{s('video.background.blur', 'Blurred')}</option>
            {backdrops.map((n) => (
              <option key={n} value={`picture:${n}`}>
                {s(`video.background.picture.${n}`, n)}
              </option>
            ))}
          </select>
        </label>
      )}
      {has('people') && (
        <section className="vc-panel" aria-label={s('video.panel.title', 'Who is here')}>
          <ul>
            <li data-panel-person="me">
              {s('video.panel.you', 'You')}
              {mine && <span data-panel-hand>{` · ${s('video.panel.hand', 'hand raised')}`}</span>}
            </li>
            {people.map((p) => (
              <li key={p.id} data-panel-person={p.id}>
                {p.label}
                {hands.includes(p.id) && <span data-panel-hand>{` · ${s('video.panel.hand', 'hand raised')}`}</span>}
                {p.muted && <span data-panel-muted>{` · ${s('video.panel.muted', 'microphone off')}`}</span>}
                {animator && hand && hands.includes(p.id) && (
                  <button className="btn" type="button" data-panel-lower={p.id} onClick={() => send(false, p.id)}>
                    {s('video.hand.lower_of', 'Lower the hand of {who}').replace('{who}', p.label)}
                  </button>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}
    </section>
  );
}
