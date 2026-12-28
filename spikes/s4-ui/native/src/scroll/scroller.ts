// What scrolls a page on a phone (ds-paging-phone), native: its ScrollView. The web build scrolls the ScrollView's
// element or the whole document (scroller.web.ts).
import type { RefObject } from 'react';
import type { ScrollView } from 'react-native';

/** `moved`: on every scroll; `touched`: the person took hold of the page. */
export type Listeners = { moved: () => void; touched: () => void };

/** Moves the page by `dy` from `y`. */
export function scrollBy(view: RefObject<ScrollView | null>, y: number, dy: number): void {
  view.current?.scrollTo({ y: Math.max(0, y + dy), animated: false });
}
export function scrollTop(view: RefObject<ScrollView | null>): void {
  view.current?.scrollTo({ y: 0, animated: false });
}
/** Native listens through the ScrollView's own props. */
export function listen(_view: RefObject<ScrollView | null>, _on: Listeners, _pull: () => void): () => void {
  return () => {};
}
