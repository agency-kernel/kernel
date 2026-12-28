// The scrolling page of a phone (ds-paging-phone): the ScrollView of the app's body and of a drawer. It tells the
// lists inside when it moves (they draw only the rows near the screen and read on near their end), lets one put the
// reader back where they were, and is pulled down to read the page again.
import { createContext, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { ActivityIndicator, RefreshControl, ScrollView, type StyleProp, type ViewStyle } from 'react-native';
import { listen, scrollBy, scrollTop } from './scroller';

export type PageScroll = {
  /** Calls `fn` on every move of the page. */
  watch(fn: () => void): () => void;
  /** Moves the page by `dy`. */
  by(dy: number): void;
  /** How many times the person took hold of the page: a list that puts them back stops when they do. */
  touches(): number;
  /** A read the pull waits for. */
  reading(p: Promise<unknown>): void;
};
const Ctx = createContext<PageScroll | null>(null);
/** The page that scrolls the block, null where none does (a unit test's render). */
export const usePageScroll = () => useContext(Ctx);

type Props = { children: ReactNode; style?: StyleProp<ViewStyle>; contentContainerStyle?: StyleProp<ViewStyle>; refresh?: () => void; label: string; tint?: string; page?: string };

/** `page`: what the page shows; another one starts at its top. `refresh`: what a pull reads again. */
export function PageScrollView({ children, style, contentContainerStyle, refresh, label, tint, page }: Props) {
  const view = useRef<ScrollView>(null);
  const y = useRef(0);
  const touches = useRef(0);
  const watchers = useRef(new Set<() => void>());
  const reads = useRef(new Set<Promise<unknown>>());
  const [refreshing, setRefreshing] = useState(false);
  const scroll = useMemo<PageScroll>(
    () => ({
      watch: (fn) => (watchers.current.add(fn), () => void watchers.current.delete(fn)),
      by: (dy) => scrollBy(view, y.current, dy),
      touches: () => touches.current,
      reading: (p) => {
        reads.current.add(p);
        void p.finally(() => reads.current.delete(p));
      },
    }),
    [],
  );
  const moved = () => watchers.current.forEach((fn) => fn());
  const pull = () => {
    if (!refresh) return;
    setRefreshing(true);
    refresh();
    // the lists start reading once they have drawn again
    setTimeout(() => void Promise.allSettled([...reads.current]).then(() => setRefreshing(false)), 50);
  };
  const latest = useRef(pull);
  latest.current = pull;
  useEffect(() => listen(view, { moved, touched: () => void (touches.current += 1) }, () => latest.current()), []);
  const was = useRef(page);
  useEffect(() => {
    if (was.current !== page) scrollTop(view);
    was.current = page;
  }, [page]);
  return (
    <Ctx.Provider value={scroll}>
      <ScrollView
        ref={view}
        style={style}
        contentContainerStyle={contentContainerStyle}
        scrollEventThrottle={16}
        onScroll={(e) => ((y.current = e.nativeEvent.contentOffset.y), moved())}
        onScrollBeginDrag={() => void (touches.current += 1)}
        refreshControl={refresh ? <RefreshControl refreshing={refreshing} onRefresh={pull} tintColor={tint} title={label} /> : undefined}
      >
        {refreshing ? <ActivityIndicator testID="page-refreshing" role="status" aria-label={label} color={tint} /> : null}
        {children}
      </ScrollView>
    </Ctx.Provider>
  );
}
