// k-client-diagnostics, the phone app in a browser (react-native-web): what the window does not catch is reported, a
// render's crash outside the blocks among them (a block's own is reported by its safety net, registry `Safe`). On a device: crashes.ts.
import { listenForCrashes } from '@s4/runtime';

/** Starts reporting; the returned function stops it. */
export function catchCrashes(): () => void {
  return listenForCrashes(window);
}
