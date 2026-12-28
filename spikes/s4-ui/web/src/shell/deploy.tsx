// k-deploy-refresh part 2, the web app's side (runtime `deploy`): the version deployed is `clients.json`'s for this
// app; a page change once another is deployed loads the page from the server; an app older than the platform allows
// shows a banner, then the update screen once nothing is in progress (its button loads the version deployed).
import { deployLocation, shellText, type DeployState, type DeployWatch, type RecordsApi } from '@s4/runtime';
import { toHash, useDeploy } from '@s4/runtime/host';
import { overlaysGone } from '../blocks/popup/web.tsx';
import { callShell } from '../blocks/video-call/shell.ts';

// the watch of the app shown (one per tab), read by the location at each page change
let watch: DeployWatch | null = null;

/** The version of app `id` that the server serves now, undefined when it cannot be read. */
export async function deployedVersion(id: string): Promise<string | undefined> {
  try {
    const r = await fetch('clients.json', { cache: 'no-store' });
    if (!r.ok) return undefined;
    const all = await r.json();
    const v = Array.isArray(all) ? all.find((c) => c?.id === id)?.app_version : undefined;
    return typeof v === 'string' ? v : undefined;
  } catch {
    return undefined;
  }
}

/** Loads `l` (or the address already shown, after the browser's Back) from the server. */
function load(l: { page: string; args: Record<string, string> } | null) {
  const at = window.location;
  if (l) window.history.pushState(null, '', `${at.pathname}${at.search}${toHash(l.page, l.args)}`);
  at.reload();
}

/** `inner`, whose page changes load the version deployed once there is another. */
export const withDeploy = <L extends Parameters<typeof deployLocation>[0]>(inner: L): L =>
  // a call under way lives in this tab: its page changes keep it (the call dock's rule), the one after it loads
  deployLocation(inner, { pageChange: () => (watch?.pageChange() ?? false) && !callShell.current() }, load);

/** Resolves once no call is under way in this tab (the update screen replaces the app, the call dock with it). */
export function callOver(): Promise<void> {
  if (!callShell.current()) return Promise.resolve();
  return new Promise((done) => {
    const stop = callShell.subscribe(() => {
      if (callShell.current()) return;
      stop();
      done();
    });
  });
}

/** Watches the version deployed and the platform's oldest (runtime `useDeploy`). */
export const useWebDeploy = (records: RecordsApi | null, app: { id: string; app_version: string }): DeployState | null =>
  useDeploy(
    records,
    { app_version: app.app_version, platform: 'web' },
    { deployed: () => deployedVersion(app.id), watching: (w) => (watch = w), overlays: () => callOver().then(overlaysGone) },
  );

/** Told at once: the app is too old, the update is asked once what is in progress is finished. */
export function UpdateSoon({ state, locale }: { state: DeployState | null; locale: string }) {
  if (!state?.tooOld || state.asking) return null;
  return (
    <div className="update-soon" role="status" data-deploy="too-old">
      {shellText(locale).updateSoon}
    </div>
  );
}

/** The update screen, once nothing is in progress: its button loads the version deployed. */
export function UpdateNeeded({ locale }: { locale: string }) {
  const t = shellText(locale);
  return (
    <div className="app update" data-state="ready" data-deploy="update">
      <main>
        <p role="alert">{t.updateNeeded}</p>
        <button type="button" className="btn" data-update onClick={() => window.location.reload()}>
          {t.updateNow}
        </button>
      </main>
    </div>
  );
}
