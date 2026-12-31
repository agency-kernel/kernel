// The hook over runtime/src/network.ts (RULE-MOBUI-070), for the web and native shells.
import { useEffect, useState } from 'react';
import { isOffline, said, watchNetwork } from './network.ts';

/** How often a phone's app without network asks again by itself (a browser is told when it comes back). */
export const ASK_AGAIN_MS = 15_000;

/** True while there is no network. `ask` is a small read, sent every ASK_AGAIN_MS where only an answer can tell that the
 *  network is back. */
export function useOffline(ask?: () => unknown): boolean {
  const [off, setOff] = useState(isOffline);
  useEffect(() => {
    const read = () => setOff(isOffline());
    const events = typeof window !== 'undefined' && typeof window.addEventListener === 'function' ? window : undefined;
    const stop = watchNetwork(read);
    events?.addEventListener('online', read);
    events?.addEventListener('offline', read);
    read();
    return () => {
      stop();
      events?.removeEventListener('online', read);
      events?.removeEventListener('offline', read);
    };
  }, []);
  useEffect(() => {
    if (!off || !ask || said() !== undefined) return;
    const h = setInterval(() => void Promise.resolve(ask()).catch(() => {}), ASK_AGAIN_MS);
    return () => clearInterval(h);
  }, [off, ask]);
  return off;
}
