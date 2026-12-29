// k-deploy-refresh part 2: the apps' watch of the version deployed and of the platform's oldest (runtime `deploy`),
// once the app has its records API; the web app and the phone app share it.
import { useEffect, useRef, useState } from 'react';
import { createDeployWatch, type DeployState, type DeployWatch } from './deploy.ts';
import { popupsFree } from './popups.ts';

type ClientApi = { client?: () => Promise<Record<string, string> | undefined> };

/** Watches once the app has an API that reads `GET /v1/me/client` (the mock has none). The API is none while a page
 *  loads: the watch keeps the last one, so a page change neither stops it nor checks again before its time. `deployed`
 *  reads the version deployed (the web only); `watching` learns the watch, for the location's page changes;
 *  `overlays` resolves once no other dialog of the renderer is open (the update screen waits for it, as popups do). */
export function useDeploy(
  records: ClientApi | null | undefined,
  app: { app_version: string; platform: string },
  opts: { deployed?: () => Promise<string | undefined>; watching?: (w: DeployWatch | null) => void; overlays?: () => Promise<void> } = {},
): DeployState | null {
  const [state, setState] = useState<DeployState | null>(null);
  const last = useRef(records);
  if (records) last.current = records;
  const api = last.current;
  useEffect(() => {
    const read = api?.client?.bind(api);
    if (!read) return;
    const w = createDeployWatch({
      current: app.app_version,
      platform: app.platform,
      deployed: opts.deployed,
      oldest: read,
      // no form with unsaved input, no other dialog open, and still no form once it closed (as the popups wait)
      free: () =>
        popupsFree()
          .then(() => opts.overlays?.())
          .then(popupsFree),
      // test hook: what the watch knows, read by the Playwright specs
      changed: (s) => (((globalThis as any).__s4deploy = s), setState(s)),
    });
    opts.watching?.(w);
    void w.check();
    // a tab shown again checks too (a phone's app has no such event: its page changes check)
    const doc = (globalThis as any).document as Document | undefined;
    const back = () => doc?.visibilityState === 'visible' && void w.check();
    doc?.addEventListener('visibilitychange', back);
    return () => {
      doc?.removeEventListener('visibilitychange', back);
      w.stop();
      opts.watching?.(null);
    };
  }, [api, app.app_version, app.platform]);
  return state;
}
