// The call dock, rendered once at the root beside the app (never under a page or its loading and error states): it holds the call of the tab's call shell
// (`shell.ts`). The room is mounted here and only here, so a page change never remounts it and its sound goes on. On
// the call page the dock lies over that page's place for the call; on any other page it is a small window with "Back
// to the call" and "Leave". Leaving ends the call; nothing else does.
import { useEffect, useLayoutEffect, useState, useSyncExternalStore } from 'react';
import { callShell, dockMode, type CallShell } from './shell.ts';
import { LiveCall } from './live.tsx';
import './styles.css';

type Box = { top: number; left: number; width: number; height: number };

/** What the dock takes from the app's last shown page: its design tokens, navigation pattern and colour scheme. The dock lies
 * beside the app (a page that loads, fails or updates never unmounts the call), so it gets them here. */
type Frame = { vars: Record<string, string>; pattern: string; scheme?: string };
let frame: Frame = { vars: {}, pattern: '' };
const frameListeners = new Set<() => void>();
const frameNow = () => frame;
const onFrame = (fn: () => void) => (frameListeners.add(fn), () => void frameListeners.delete(fn));

/** Called by the app frame while it renders a page; the dock is told afterwards, only when something changed. */
export function showDockFrame(vars: Record<string, string>, pattern: string, scheme?: string) {
  if (frame.pattern === pattern && frame.scheme === scheme && JSON.stringify(frame.vars) === JSON.stringify(vars)) return;
  frame = { vars, pattern, scheme };
  queueMicrotask(() => frameListeners.forEach((fn) => fn()));
}

export function CallDock({ shell = callShell }: { shell?: CallShell }) {
  const call = useSyncExternalStore(shell.subscribe, shell.current, shell.current);
  const slot = useSyncExternalStore(shell.subscribe, shell.slot, shell.slot);
  const mode = dockMode(call, slot);
  const { vars, pattern, scheme } = useSyncExternalStore(onFrame, frameNow, frameNow);
  const box = useSlotBox(mode === 'full' ? slot : null);
  const [dock, setDock] = useState<HTMLElement | null>(null);
  const height = useHeight(dock);
  // the call page keeps room for the full-size call: its place grows to the dock's height
  useLayoutEffect(() => {
    if (slot) slot.style.minHeight = mode === 'full' && height ? `${height}px` : '';
  }, [slot, mode, height]);
  if (!call) return null;
  const s = call.s;
  return (
    <aside
      className="vc-dock"
      data-call-dock={mode}
      data-pattern={pattern}
      data-scheme={scheme}
      aria-label={s('video.call_window', 'Call under way')}
      style={{ ...vars, ...(mode === 'full' && box ? { position: 'fixed', ...box, height: 'auto' } : {}) } as any}
      ref={setDock}
    >
      {mode === 'mini' && (
        <div className="vc-dock-bar">
          <button type="button" data-call-back onClick={() => (window.location.hash = call.home)}>
            {s('video.back_to_call', 'Back to the call')}
          </button>
        </div>
      )}
      <LiveCall key={call.id} room={call.room} renew={call.renew} board={call.board} hand={call.hand} s={s} onLeft={() => shell.end()} />
    </aside>
  );
}

/** The element's height, followed as its content changes (cameras arrive, buttons wrap). */
function useHeight(el: HTMLElement | null): number {
  const [h, setH] = useState(0);
  useEffect(() => {
    if (!el) return setH(0);
    const measure = () => setH(el.offsetHeight);
    measure();
    const ro = typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null;
    ro?.observe(el);
    return () => ro?.disconnect();
  }, [el]);
  return h;
}

/** The place's box in the window, followed as the page lays out, scrolls or resizes. */
function useSlotBox(slot: HTMLElement | null): Box | null {
  const [box, setBox] = useState<Box | null>(null);
  useEffect(() => {
    if (!slot) return setBox(null);
    const measure = () => {
      const r = slot.getBoundingClientRect();
      setBox({ top: r.top, left: r.left, width: r.width, height: r.height });
    };
    measure();
    const ro = typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null;
    ro?.observe(slot);
    ro?.observe(document.body);
    window.addEventListener('resize', measure);
    window.addEventListener('scroll', measure, true);
    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', measure);
      window.removeEventListener('scroll', measure, true);
    };
  }, [slot]);
  return box;
}
