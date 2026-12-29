// The rows of a long list near the screen (ds-paging-phone): a screen above, the screen, a screen below. The others are
// an empty space of their height, so a list of a thousand rows scrolls as a short one does.
import { useCallback, useEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { useWindowDimensions, View } from 'react-native';
import type { Row } from '@s4/runtime';
import { rowsBetween, rowStarts } from './long-list.ts';
import { usePageScroll } from './PageScroll.tsx';

/** Where a list was left: its first row on the screen, how far that row's top was from the screen's, the heights. */
export type Left = { id: string; top: number };

/** Lists up to this long are drawn whole. */
const SHORT = 30;
/** How long a list keeps putting its reader back while the page around it still loads. */
const SETTLE_MS = 1500;

/** The top of a view on the screen. */
const topOf = (box: RefObject<View | null>, then: (top: number) => void) => box.current?.measureInWindow((_x, y) => then(y));

type Props = { rows: Row[]; /** How long the whole list is; -1 while nobody can say (ARIA's own word for it). */ total: number; gap: number; heights: Map<string, number>; row: (row: Row, i: number) => ReactNode; nearEnd: () => void; left: Left | null; leave: (l: Left) => void };

export function NearRows({ rows, total, gap, heights, row, nearEnd, left, leave }: Props) {
  const scroll = usePageScroll();
  const { height } = useWindowDimensions();
  const box = useRef<View>(null);
  const ids = rows.map((r) => String(r.id));
  const starts = rowStarts(ids, heights, gap);
  const now = useRef({ ids, starts, nearEnd, leave, height });
  now.current = { ids, starts, nearEnd, leave, height };
  const at = left ? ids.indexOf(left.id) : -1;
  const [[first, last], setRange] = useState<[number, number]>(() => (at > 0 ? [Math.max(0, at - 5), at + 15] : [0, SHORT]));
  const settling = useRef(at >= 0);
  const look = useCallback(() => {
    topOf(box, (top) => {
      const { ids, starts, height, nearEnd, leave } = now.current;
      const next = rowsBetween(starts, -top - height, -top + 2 * height);
      setRange((r) => (r[0] === next[0] && r[1] === next[1] ? r : next));
      if (settling.current) return;
      const seen = rowsBetween(starts, -top, -top + height)[0];
      if (ids[seen] !== undefined) leave({ id: ids[seen], top: top + starts[seen] });
      if (top + starts[starts.length - 1] < 2 * height) nearEnd();
    });
  }, []);
  useEffect(() => scroll?.watch(look), [scroll]);
  useEffect(look, [rows, height]);
  // back from a record: the row that was first on the screen goes back to its place, again while what is above it loads
  useEffect(() => {
    if (!scroll) return;
    // another list (a filter, a search) chosen from deep in the last one: from its first row
    if (!left || at < 0) return topOf(box, (top) => top < 0 && scroll.by(top));
    const [touches, until] = [scroll.touches(), Date.now() + SETTLE_MS];
    const stop = () => {
      clearInterval(timer);
      settling.current = false;
      look();
    };
    const timer = setInterval(() => {
      // asked once measured, which takes a moment: a scroll made meanwhile is the reader's
      topOf(box, (top) => {
        if (scroll.touches() !== touches || Date.now() > until) return stop();
        const i = now.current.ids.indexOf(left.id);
        const off = i < 0 ? 0 : top + now.current.starts[i] - left.top;
        if (Math.abs(off) > 1) scroll.by(off);
      });
    }, 50);
    return () => clearInterval(timer);
  }, []);
  // a row's own height, once drawn: the space of the others follows it
  const [, redraw] = useState(0);
  const measured = (id: string, h: number) => {
    if (Math.abs((heights.get(id) ?? -1) - h) < 1) return;
    heights.set(id, h);
    redraw((n) => n + 1);
  };
  const all = !scroll || rows.length <= SHORT;
  const [a, b] = all ? [0, rows.length] : [Math.min(first, rows.length), Math.min(last, rows.length)];
  return (
    <View ref={box} role="list" collapsable={false}>
      {a > 0 ? <View style={{ height: starts[a] }} /> : null}
      {rows.slice(a, b).map((r, i) => (
        <View key={String(r.id)} role="listitem" aria-setsize={total} aria-posinset={a + i + 1} testID={`row-${r.id}`} onLayout={(e) => measured(String(r.id), e.nativeEvent.layout.height - gap)} style={{ paddingBottom: gap }}>
          {row(r, a + i)}
        </View>
      ))}
      {b < rows.length ? <View style={{ height: starts[rows.length] - starts[b] }} /> : null}
    </View>
  );
}
