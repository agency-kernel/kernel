// k-deploy-refresh part 2: open pages move to the version now deployed at their next page change, and an app older
// than its platform's oldest version (`GET /v1/me/client`, the platform's `client.min_version`) asks to update
// without losing a form in progress.
// - Deployed: on the web, the version the server now serves (`clients.json`). A page that knows a different one loads
//   the next page it goes to from the server instead of drawing it itself: the person left the page they were on, so
//   nothing in progress is lost (a kept offline save stays on the device). A phone's app has none: its store updates it.
// - Too old: the person is told at once (a banner), and asked to update (the update screen) only once no form holds
//   unsaved input and no other dialog is open (`popupsFree` and the renderer's dialogs, as popups wait, ADR 036).
// Checked when the app opens, at each page change and when the tab comes back, at most once every `gap` ms; a check
// that fails (offline, refused) changes nothing.

/** `a` is older than `b`, number by number (`MAJOR.MINOR.PATCH`); a version that is not one is never older. */
export function olderVersion(a: string, b: string): boolean {
  const v = /^(\d+)\.(\d+)\.(\d+)$/;
  const pa = v.exec(a);
  const pb = v.exec(b);
  if (!pa || !pb) return false;
  for (let i = 1; i <= 3; i++) if (Number(pa[i]) !== Number(pb[i])) return Number(pa[i]) < Number(pb[i]);
  return false;
}

export type DeployState = {
  /** A version other than this one is deployed: the next page change loads it. */
  newer: boolean;
  /** This app is older than its platform allows: the oldest version allowed. */
  tooOld: string | null;
  /** Too old, and nothing in progress: the update screen is shown. */
  asking: boolean;
};

export type DeployDeps = {
  /** This app's version and platform (`web`, `ios`, `android`). */
  current: string;
  platform: string;
  /** The version deployed now (the web only); undefined when it cannot be read. */
  deployed?: () => Promise<string | undefined>;
  /** The platform's oldest versions (`GET /v1/me/client`); undefined when they cannot be read. */
  oldest: () => Promise<Record<string, string> | undefined>;
  /** Resolves once no form has unsaved input and no other dialog is open. */
  free: () => Promise<void>;
  changed: (s: DeployState) => void;
  /** Least time between two checks, in ms (default 30 s). */
  gap?: number;
  now?: () => number;
};

export const DEPLOY_CHECK_GAP_MS = 30_000;

export function createDeployWatch(d: DeployDeps) {
  const now = d.now ?? Date.now;
  const gap = d.gap ?? DEPLOY_CHECK_GAP_MS;
  let state: DeployState = { newer: false, tooOld: null, asking: false };
  let last = -Infinity;
  let running: Promise<void> | null = null;
  let stopped = false;
  const set = (s: Partial<DeployState>) => {
    if (stopped) return;
    state = { ...state, ...s };
    d.changed(state);
  };
  const ask = async (min: string) => {
    await d.free();
    if (!stopped && state.tooOld === min) set({ asking: true });
  };
  const run = async () => {
    const [deployed, oldest] = await Promise.all([d.deployed?.().catch(() => undefined), d.oldest().catch(() => undefined)]);
    if (stopped) return;
    if (deployed !== undefined && deployed !== d.current && !state.newer) set({ newer: true });
    const min = oldest?.[d.platform];
    if (oldest && !(min && olderVersion(d.current, min))) {
      if (state.tooOld) set({ tooOld: null, asking: false });
    } else if (min && olderVersion(d.current, min) && state.tooOld !== min) {
      set({ tooOld: min, asking: false });
      void ask(min);
    }
  };
  return {
    state: () => state,
    /** Checks again, unless one ran less than `gap` ago (or runs now). */
    check(): Promise<void> {
      if (stopped) return Promise.resolve();
      if (running) return running;
      if (now() - last < gap) return Promise.resolve();
      last = now();
      running = run().finally(() => (running = null));
      return running;
    },
    /** A page change: true when the page should be loaded from the server (a newer version is deployed). */
    pageChange(): boolean {
      void this.check();
      return state.newer;
    },
    stop() {
      stopped = true;
    },
  };
}
export type DeployWatch = ReturnType<typeof createDeployWatch>;

type Loc = { page: string; args: Record<string, string> };
type Location = { get(): Loc; set(l: Loc): void; subscribe(fn: () => void): () => void };

/** A location whose page changes load the page from the server once a newer version is deployed (`load` sets the
 *  new address and loads it); else it is `inner`. The browser's own Back and Forward change pages too. Only a change
 *  to another page counts: new args on the page shown (a tab preset, a timeframe, a drawer) keep it, and what is typed
 *  in it. */
export function deployLocation<L extends Location>(inner: L, watch: Pick<DeployWatch, 'pageChange'>, load: (l: Loc | null) => void): L {
  // the page drawn, which a subscriber learns from the address before the location's own `get` moves on
  let shown = inner.get().page;
  const other = (page: string) => page !== shown && watch.pageChange();
  return {
    ...inner,
    set: (l: Loc) => {
      if (other(l.page)) return load(l);
      shown = l.page;
      inner.set(l);
    },
    subscribe: (fn: () => void) =>
      inner.subscribe(() => {
        const page = inner.get().page;
        if (other(page)) return load(null);
        shown = page;
        fn();
      }),
  };
}
