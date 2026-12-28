// What scrolls a page on phone web: the ScrollView's element, or the whole document where the page is as tall as its
// content. The browser has no RefreshControl, so a pull down from the top of the page is read here.
import type { RefObject } from 'react';
import type { ScrollView } from 'react-native';
import type { Listeners } from './scroller.ts';

/** How far the page is pulled, in px, before it is read again. */
const PULL = 80;

function element(view: RefObject<ScrollView | null>): HTMLElement {
  const own = view.current?.getScrollableNode?.() as unknown as HTMLElement | undefined;
  return own && own.scrollHeight > own.clientHeight + 1 ? own : (document.scrollingElement as HTMLElement);
}
export function scrollBy(view: RefObject<ScrollView | null>, _y: number, dy: number): void {
  element(view).scrollTop += dy;
}
export function scrollTop(view: RefObject<ScrollView | null>): void {
  element(view).scrollTop = 0;
}
export function listen(view: RefObject<ScrollView | null>, on: Listeners, pull: () => void): () => void {
  // Back puts the browser's own remembered offset, in px, while what is above a list is still loading and shorter: the
  // rows then end up elsewhere. A list goes back to its row instead (NearRows), a page to its top.
  history.scrollRestoration = 'manual';
  let from: number | null = null;
  const start = (e: TouchEvent) => {
    on.touched();
    const own = view.current?.getScrollableNode?.() as unknown as HTMLElement | undefined;
    from = e.touches.length === 1 && own?.contains(e.target as Node) && element(view).scrollTop <= 0 ? e.touches[0].clientY : null;
  };
  const end = (e: TouchEvent) => {
    if (from !== null && e.changedTouches[0].clientY - from > PULL && element(view).scrollTop <= 0) pull();
    from = null;
  };
  const passive = { passive: true, capture: true } as const;
  document.addEventListener('scroll', on.moved, passive);
  document.addEventListener('wheel', on.touched, passive);
  document.addEventListener('touchstart', start, passive);
  document.addEventListener('touchend', end, passive);
  window.addEventListener('resize', on.moved);
  return () => {
    document.removeEventListener('scroll', on.moved, passive);
    document.removeEventListener('wheel', on.touched, passive);
    document.removeEventListener('touchstart', start, passive);
    document.removeEventListener('touchend', end, passive);
    window.removeEventListener('resize', on.moved);
  };
}
