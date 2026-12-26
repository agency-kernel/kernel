// The popups of the app on screen, for both renderers (ADR 036): one flow per signed-in person, told of every page and
// every command that succeeded.
import { useEffect, useState } from 'react';
import type { RecordsApi } from './records.ts';
import { createPopupFlow, holdPopups, popupsFree, type PopupFlow, type PopupState } from './popups.ts';
import type { RenderCtx } from './host.tsx';

const NONE: PopupState = { popup: null, banners: [], error: null };

const pageOf = (ctx: RenderCtx) => (ctx.doc.route === 'page.home' ? ctx.doc.page : ctx.doc.route);

/** Popups wait while `on` holds (unsaved input, an open sheet). */
export function useHoldPopups(on: boolean) {
  useEffect(() => (on ? holdPopups() : undefined), [on]);
}

/** What draws the flow now. */
type View = { draw(s: PopupState): void; go(route: string): void; overlays(): Promise<void> };
type Live = { api: RecordsApi; platform: string; flow: PopupFlow; attach(v: View): () => void; stop(): void };
/** The signed-in person's flow. It outlives the component: the host takes the app off the screen while a page's
 *  document waits for its live changes (overlay-live.ts), and the page that follows is no new sign-in. */
let live: Live | null = null;

function liveFlow(api: RecordsApi, platform: string, route: string): Live {
  if (live?.api === api && live.platform === platform) return live;
  live?.stop();
  let view: View | null = null;
  let state = NONE;
  let waiting: (() => void)[] = [];
  // nothing is asked, shown or marked while nothing draws it
  const drawn = (): Promise<void> => (view ? Promise.resolve() : new Promise<void>((r) => waiting.push(r)).then(drawn));
  const flow = createPopupFlow({
    ask: (at, seen) => api.popupsNow(at, platform, seen),
    mark: (id, revision, mark) => api.markPopup(id, revision, mark),
    free: () => popupsFree().then(drawn).then(() => view?.overlays()).then(popupsFree).then(drawn),
    go: (r) => view?.go(r),
    changed: (s) => {
      state = s;
      view?.draw(s);
    },
  });
  const off = api.onWritten((command) => flow.after(command));
  live = {
    api,
    platform,
    flow,
    attach(v) {
      view = v;
      v.draw(state);
      const now = waiting;
      waiting = [];
      now.forEach((f) => f());
      return () => {
        if (view === v) view = null;
      };
    },
    stop() {
      flow.stop();
      off();
    },
  };
  flow.start(route);
  return live;
}

/** Never for a newcomer (k-signup-screen): the agency's popups are the agency's own, which they may not read. */
const isOn = (ctx: RenderCtx) => ctx.doc.nav.popups === true && ctx.api.kind === 'records' && !ctx.newcomer;
/** The flow of the app on screen; none where its navigation does not turn popups on, so nothing is ever asked. The only
 *  way to one. */
export const flowOf = (ctx: RenderCtx, platform: string): Live | null => (isOn(ctx) ? liveFlow(ctx.api as RecordsApi, platform, pageOf(ctx)) : null);

/** `overlays`: resolves once no other dialog of the renderer is open. */
export function usePopups(ctx: RenderCtx, platform: string, overlays: () => Promise<void> = popupsFree): PopupState & { act: PopupFlow['act'] } {
  const on = isOn(ctx);
  const [state, setState] = useState(NONE);
  // the page itself where the home address shows one
  const route = pageOf(ctx);
  const { api, navigate } = ctx;
  useEffect(() => {
    const flow = flowOf(ctx, platform);
    if (!flow) return setState(NONE);
    return flow.attach({ draw: setState, go: (r) => navigate(r), overlays });
  }, [api, on, platform, navigate, overlays]);
  useEffect(() => {
    flowOf(ctx, platform)?.flow.page(route);
  }, [route, on, api, platform]);
  return { ...state, act: async (p, what) => flowOf(ctx, platform)?.flow.act(p, what) };
}
