// The call shell (row k-call-shell): one call per tab that outlives page changes. The call page starts it; the app
// frame's dock (`dock.tsx`) holds the room, so opening another page keeps the call, its sound included, in a small
// window. Only leaving ends it (or starting another call, which replaces it). No React here: the store is tested alone.
import type { LiveRoom } from './logic.ts';
import type { BoardApi } from './board-view.tsx';
import type { HandApi } from './controls.tsx';
import type { ChatApi } from './chat-view.tsx';
import type { AssistantApi } from './assistant-view.tsx';

/** A call to start: its room, the page it was started from (to go back), the join it came from (`key`, so the call
 * page knows its own call when it is opened again) and the page's strings. */
export type CallStart = {
  room: LiveRoom;
  /** Asks the join route again for this call: a new token (row k-call-reconnect), or null. */
  renew: () => Promise<LiveRoom | null>;
  key: string;
  home: string;
  /** The session's whiteboard routes (row k-call-whiteboard), when the call page has a board. */
  board?: BoardApi;
  /** The session's hand route (row k-call-controls), when the call page has one. */
  hand?: HandApi;
  /** The session's chat routes (row k-call-chat-files), when the call page has a chat. */
  chat?: ChatApi;
  /** The session assistant's route (f-ai-assistant), when the call page has one and the join answer offers it. */
  assistant?: AssistantApi;
  s: (key: string, fallback?: string) => string;
};
/** The call under way: what started it, and its own id (one per call: the dock mounts one room per id). */
export type ActiveCall = CallStart & { id: number };

type Listener = () => void;

export type CallShell = {
  current(): ActiveCall | null;
  /** Starts a call, ending any other one first; the same join again keeps the call as it is (a new token for it
   * included: the join route mints one on each answer). */
  start(call: CallStart): void;
  /** Ends the call (the person left). */
  end(): void;
  /** The call page's place for the full-size call, or null when that page is not shown. */
  slot(): HTMLElement | null;
  setSlot(el: HTMLElement | null): void;
  subscribe(fn: Listener): () => void;
};

export function createCallShell(): CallShell {
  let call: ActiveCall | null = null;
  let serial = 0;
  let place: HTMLElement | null = null;
  const listeners = new Set<Listener>();
  const tell = () => listeners.forEach((fn) => fn());
  return {
    current: () => call,
    start(next) {
      if (call && call.key === next.key) return;
      call = { ...next, id: ++serial };
      tell();
    },
    end() {
      if (!call) return;
      call = null;
      tell();
    },
    slot: () => place,
    setSlot(el) {
      if (place === el) return;
      place = el;
      tell();
    },
    subscribe(fn) {
      listeners.add(fn);
      return () => void listeners.delete(fn);
    },
  };
}

/** The tab's one call shell. */
export const callShell = createCallShell();

/** How the dock shows the call: over the call page's place, in a small window on any other page, or not at all. */
export function dockMode(call: ActiveCall | null, slot: HTMLElement | null): 'none' | 'full' | 'mini' {
  if (!call) return 'none';
  return slot ? 'full' : 'mini';
}
