// k-client-diagnostics, the phone app in a browser (react-native-web): what the window does not catch is reported, a
// render's crash outside the blocks among them (a block's own is reported by its safety net, registry `Safe`). On a device: crashes.ts.
import { listenForCrashes, startedOnce } from '@s4/runtime';

function start(): () => void {
  return listenForCrashes(window);
}

/** Starts reporting, once however many ask (the entry, then the shell's effect); the returned function stops it when
 *  the last one is done. */
export const catchCrashes = startedOnce(start);
