// A stand-in for the LiveKit client chunk (`livekit-client.esm-*.js`), served by a browser test in its place: a room
// that joins at once and has no media server, while its own microphone and camera are LiveKit's real track classes
// (`createLocalAudioTrack`, `createLocalVideoTrack`, their `restartTrack`, `setDeviceId`, `mute`, processors), loaded
// from the real chunk (the same URL with `?real`, which the test lets through), on the browser's own fake devices
// (Chromium's). Test hooks on `window.__lk` bring other people in, mute them, send the server's messages, cut the
// line, read what the own tracks are and what the camera sends, and make a device fail. A person brought in may carry
// attributes (a watcher's `role: watcher`, row k-call-guests) and leave again. Only what the call page uses is here.
export const FAKE_LIVEKIT = String.raw`
const real = await import(new URL(import.meta.url).pathname + '?real');
// \`refuse\`: so many next connections are refused, as LiveKit refuses one, with its reason (k-client-diagnostics)
const lk = (window.__lk ??= { calls: [], rooms: [], failing: new Set(), refuse: 0 });
const log = (...a) => lk.calls.push(JSON.parse(JSON.stringify(a ?? null)));
// a device the test made fail: asking for it (the exact id) is refused as a browser refuses a busy device, after
// \`lk.failAfterMs\` (a refusal that comes late)
const gum = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
navigator.mediaDevices.getUserMedia = async (c) => {
  for (const k of ['audio', 'video']) {
    const id = c?.[k]?.deviceId;
    const want = typeof id === 'object' ? id?.exact ?? id?.ideal : id;
    if (want && lk.failing.has(want)) {
      if (lk.failAfterMs) await new Promise((done) => setTimeout(done, lk.failAfterMs));
      throw new DOMException('Could not start the device', 'NotReadableError');
    }
  }
  return gum(c);
};
export const RoomEvent = real.RoomEvent;
export const DisconnectReason = real.DisconnectReason;
export const Track = real.Track;
// what LiveKit's background processor takes from the client (row k-call-controls)
export const getLogger = real.getLogger;
class Emitter {
  constructor() { this.h = new Map(); }
  on(e, f) { if (!this.h.has(e)) this.h.set(e, []); this.h.get(e).push(f); return this; }
  emit(e, ...a) { (this.h.get(e) || []).forEach((f) => f(...a)); }
}
class LocalParticipant {
  constructor(room, id) { this.room = room; this.identity = id; this.pubs = new Map(); }
  getTrackPublication(src) { return this.pubs.get(src); }
  // as LiveKit: the first time makes the track with the options given; later, off mutes it and on unmutes it
  async enable(src, on, opts, make) {
    log(src, on, opts ?? null);
    const pub = this.pubs.get(src);
    if (pub) return on ? pub.track.unmute() : pub.track.mute();
    if (!on) return;
    const track = await make(opts);
    const p = { kind: track.kind, source: src, track };
    this.pubs.set(src, p);
    if (track.kind === 'video') this.room.emit(RoomEvent.LocalTrackPublished, p, this);
  }
  setMicrophoneEnabled(on, opts) { return this.enable(Track.Source.Microphone, on, opts, (o) => real.createLocalAudioTrack(o)); }
  setCameraEnabled(on, opts) { return this.enable(Track.Source.Camera, on, opts, (o) => real.createLocalVideoTrack(o)); }
  async setScreenShareEnabled(on) { log('screen', on); }
}
export class Room extends Emitter {
  constructor() { super(); this.remoteParticipants = new Map(); lk.rooms.push(this); }
  async connect(url, token) {
    log('connect', url, token);
    if (lk.refuse > 0 && lk.refuse--) throw Object.assign(new Error('could not establish signal connection'), { reasonName: 'ServerUnreachable' });
    this.localParticipant = new LocalParticipant(this, token.split('-')[0]);
  }
  async disconnect() {
    log('disconnect');
    for (const p of this.localParticipant?.pubs.values() ?? []) p.track.stop();
  }
  // as LiveKit's: the exact device, on each own track of that kind
  async switchActiveDevice(kind, id, exact = true) {
    log('switch', kind, id);
    const p = this.localParticipant.pubs.get(kind === 'audioinput' ? Track.Source.Microphone : Track.Source.Camera);
    return p ? p.track.setDeviceId(exact ? { exact: id } : id) : true;
  }
}
const room = () => lk.rooms[lk.rooms.length - 1];
lk.join = (id, muted = false, attributes = {}) => {
  const p = { identity: id, isMicrophoneEnabled: !muted, attributes };
  room().remoteParticipants.set(id, p);
  room().emit(RoomEvent.ParticipantConnected, p);
};
lk.leave = (id) => {
  const p = room().remoteParticipants.get(id);
  room().remoteParticipants.delete(id);
  room().emit(RoomEvent.ParticipantDisconnected, p);
};
lk.mute = (id, m) => {
  const p = room().remoteParticipants.get(id);
  p.isMicrophoneEnabled = !m;
  room().emit(m ? RoomEvent.TrackMuted : RoomEvent.TrackUnmuted, {}, p);
};
// a message from a person in the call (a sender), which the page must not take for the server's
lk.fromPerson = (who, topic, obj) => room().emit(RoomEvent.DataReceived, new TextEncoder().encode(JSON.stringify(obj)), { identity: who }, undefined, topic);
lk.server = (topic, obj) => room().emit(RoomEvent.DataReceived, new TextEncoder().encode(JSON.stringify(obj)), undefined, undefined, topic);
// the line lost (not another device): the page joins again
lk.drop = () => {
  const r = room();
  for (const p of r.localParticipant.pubs.values()) p.track.stop();
  r.emit(RoomEvent.Disconnected, 'SIGNAL_CLOSE');
};
// the own microphone or camera as it is now: its device, whether it runs, its settings and its processor
lk.own = (src) => {
  const t = room().localParticipant?.pubs.get(src)?.track;
  const m = t?.mediaStreamTrack;
  // the source track's settings: with a processor, the track sent is the processed one
  const from = t?.getSourceTrackSettings();
  return t ? { deviceId: from.deviceId, live: m.readyState === 'live', muted: t.isMuted, settings: from, processor: t.getProcessor()?.name ?? null } : null;
};
// what the own camera sends now (the processed track when there is a processor), as one frame: its mean colour, how
// sharp it is (the mean difference between a pixel and the one to its right) and how crisp its edges are (the
// thousandth largest such difference), or null when it sends nothing. Measured on 160x90, or on the frame's own size
// when \`full\`. The mean says little about a blur: the fake camera's moving figure makes one frame up to twice as
// sharp as the next, blurred or not (orch #108); its crisp lines are 216 on every frame, and below 20 once blurred
lk.look = async (src, full) => {
  const t = room().localParticipant?.pubs.get(src)?.track;
  const m = t?.getProcessor()?.processedTrack ?? t?.mediaStreamTrack;
  if (!m || m.readyState !== 'live' || t.isMuted) return null;
  const v = document.createElement('video');
  v.muted = true;
  v.srcObject = new MediaStream([m]);
  await v.play();
  await new Promise((done) => v.requestVideoFrameCallback(() => done()));
  const w = full ? v.videoWidth : 160, h = full ? v.videoHeight : 90;
  const c = document.createElement('canvas');
  c.width = w;
  c.height = h;
  const x = c.getContext('2d', { willReadFrequently: true });
  x.drawImage(v, 0, 0, w, h);
  v.pause();
  v.srcObject = null;
  const d = x.getImageData(0, 0, w, h).data;
  let r = 0, g = 0, b = 0, edge = 0;
  const steps = [];
  for (let i = 0; i < d.length; i += 4) {
    r += d[i]; g += d[i + 1]; b += d[i + 2];
    if ((i / 4) % w < w - 1) {
      const q = Math.abs(d[i] - d[i + 4]) + Math.abs(d[i + 1] - d[i + 5]) + Math.abs(d[i + 2] - d[i + 6]);
      edge += q;
      steps.push(q);
    }
  }
  steps.sort((p, q) => q - p);
  const n = w * h;
  return { r: r / n, g: g / n, b: b / n, edge: edge / n, crisp: steps[Math.min(1000, steps.length - 1)] };
};
`;
