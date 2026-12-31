// RULE-MOBUI-070: whether this device has no network, for the line the shell shows ("No network…"). A browser says it
// itself (`navigator.onLine` and its events). A phone's app has no such word: there a request that met no network says
// it, and the next answer, whatever it is, takes it back. What is not known counts as online.
let unreached = false;
const watching = new Set<() => void>();
export const watchNetwork = (w: () => void): (() => void) => (watching.add(w), () => void watching.delete(w));
/** What the browser says, nothing where it has no word for it. */
export const said = (): boolean | undefined => (typeof navigator !== 'undefined' && typeof navigator.onLine === 'boolean' ? navigator.onLine : undefined);

export const isOffline = (): boolean => (said() === undefined ? unreached : said() === false);

/** What a request to the server met: an answer (`true`), or no network. One the app itself stopped says nothing. */
export function noteReached(ok: boolean): void {
  if (unreached === !ok) return;
  unreached = !ok;
  for (const w of [...watching]) w();
}
