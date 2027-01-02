// k-push-register (ADR 045): this app on this device registers itself for the person signed in, so the agency's messages
// can reach the phone. The server decides whose device it is; the app only hands over the platform's token.
//
// - The token comes from a source the app's shell puts in place (`globalThis.__s4push`): the phone's or the browser's
//   push service. With none (every app until the platform has a push project) nothing is read and nothing is sent.
// - Sent at every start and when the platform changes it. A source that gives none (the person did not allow
//   notifications) registers nothing; asking the person is the source's part, never done here.
// - Signing out removes the device from the server and gives the token back to the platform. Either may fail without
//   network, so the device keeps a mark until the token is given back: the next start tries again, whoever is there or
//   nobody, and registers no one before it worked.
// - The same when the device was last registered for another person or agency (a page left without signing out): the old
//   token is given back before a new one is sent, as an agency cannot take a device out of another one.

import { useEffect, useRef } from 'react';
import { replayKey } from './records.ts';

/** The platform's push service. `platform` as the server names it. */
export type PushSource = {
  platform: 'ios' | 'android' | 'web';
  /** The device's token; null when the person did not allow notifications. */
  token(): Promise<string | null>;
  /** Gives the token back: the platform delivers nothing for it any more. */
  forget(): Promise<void>;
  /** Tells a token the platform changed while the app runs; answers how to stop. */
  changed?(f: (token: string) => void): () => void;
};

/** What the records API offers here: each answers the reason's code when refused, null when done. */
export type DevicesApi = {
  putDevice(device: string, token: string, platform: string): Promise<string | null>;
  dropDevice(device: string): Promise<string | null>;
};

type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;
const DEVICE = 's4.push.device'; // this install's id, a random UUID: it names nobody
const OWNER = 's4.push.owner'; // whose messages the token is registered for, or LEFT; gone once it is given back
const LEFT = '-'; // who it was signed out; an owner is always `<agency>/<person>`

export function pushSource(): PushSource | undefined {
  return (globalThis as { __s4push?: PushSource }).__s4push;
}

type Held = { leave(): Promise<void> };
let active: Held | null = null;
let giving: Promise<void> = Promise.resolve(); // the last token on its way back

/** Gives the token back; only then does the device forget whose it was. */
function giveBack(source: PushSource, store: Store): Promise<void> {
  giving = source.forget().then(() => drop(store, OWNER));
  return giving;
}

/** At a start with nobody signed in: gives back the token of who signed out, where that failed before. */
export async function giveBackLeft(source: PushSource, store: Store): Promise<void> {
  await giving.catch(() => undefined);
  if (read(store, OWNER) === LEFT) await giveBack(source, store).catch(() => undefined);
}

/** Registers this device for `owner` (the agency and the person); `stop` sends nothing for them any more. */
export function registerDevice(api: DevicesApi, source: PushSource, owner: string, store: Store, newId: () => string = replayKey): { sent: Promise<void>; stop(): void } {
  let gone = false;
  let clear = false; // no token of somebody else is left on this device
  let device = read(store, DEVICE) ?? '';
  if (!device) keep(store, DEVICE, (device = newId()));
  // one after another: a removal follows a registration still on its way, never the other way round
  let puts: Promise<unknown> = Promise.resolve();
  const send = (token: string) =>
    (puts = puts.then(async () => {
      if (gone || !clear) return;
      keep(store, OWNER, owner);
      const no = await api.putDevice(device, token, source.platform);
      if (no !== 'push.device_taken' || gone) return;
      keep(store, DEVICE, (device = newId()));
      await api.putDevice(device, token, source.platform);
    })).catch(() => undefined);
  const held: Held = {
    leave: async () => {
      gone = true;
      keep(store, OWNER, LEFT);
      const before = puts;
      // at once, as the page is about to leave, and again after a registration that was still on its way
      const now = [api.dropDevice(device), giveBack(source, store)];
      await Promise.allSettled([...now, before.then(() => api.dropDevice(device))]);
    },
  };
  active = held;
  const first = (async () => {
    await giving.catch(() => undefined);
    const was = read(store, OWNER);
    if (was && was !== owner) await giveBack(source, store);
    clear = true;
    const token = await source.token();
    if (token) await send(token);
  })().catch(() => undefined);
  const unfollow = source.changed?.((token) => void send(token));
  return { sent: first, stop: () => ((gone = true), unfollow?.()) };
}

/** Signing out: no message of who leaves reaches this device. */
export function forgetDevice(): Promise<void> {
  const held = active;
  active = null;
  return held ? held.leave() : Promise.resolve();
}

/** Registers the device once the app has its records API, and again when another person or agency is shown. */
export function usePushDevice(api: DevicesApi | undefined, owner: string): void {
  // the newest API: a change of language makes another one, for the same person
  const now = useRef(api);
  now.current = api ?? now.current;
  const ready = !!api;
  useEffect(() => {
    const source = pushSource();
    if (!source) return;
    if (!ready) return void giveBackLeft(source, deviceStorage);
    const { stop } = registerDevice({ putDevice: (...a) => now.current!.putDevice(...a), dropDevice: (d) => now.current!.dropDevice(d) }, source, owner, deviceStorage);
    return stop;
  }, [ready, owner]);
}

// read at each use: a browser that blocks storage throws on the name itself, and a phone has none yet
const deviceStorage: Store = {
  getItem: (k) => globalThis.localStorage.getItem(k),
  setItem: (k, v) => globalThis.localStorage.setItem(k, v),
  removeItem: (k) => globalThis.localStorage.removeItem(k),
};

// A blocked storage (a private window) keeps nothing: the id then lasts the visit.
function read(store: Store, key: string): string | null {
  try {
    return store.getItem(key);
  } catch {
    return null;
  }
}
function keep(store: Store, key: string, value: string): void {
  try {
    store.setItem(key, value);
  } catch {
    // blocked
  }
}
function drop(store: Store, key: string): void {
  try {
    store.removeItem(key);
  } catch {
    // blocked
  }
}
