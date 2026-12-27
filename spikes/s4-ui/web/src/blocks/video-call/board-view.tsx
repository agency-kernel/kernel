// The call's shared whiteboard (row k-call-whiteboard), shown under the call by the dock (`live.tsx`), so a page change
// keeps it with the call. It reads the board from the server when it opens (a late arrival sees the whole board), and
// again when the call tells it of a change it cannot show itself, and every few seconds while the call lasts in case
// a message was lost (`board.ts`). Strokes are drawn with perfect-freehand (MIT). Only the server's answer is ever shown
// as the board: a line drawn here is posted, and the answer (or a refusal) replaces it. The animator gets "Clear" and,
// when the agency lets one pupil draw, the choice of who draws among the people in the call.
import { memo, useCallback, useEffect, useRef, useState } from 'react';
import { getStroke } from 'perfect-freehand';
import { BOARD_POLL_MS, boardOf, boardPoint, COLORS, pointsOf, SIDE, told, WIDTHS, type Board, type Stroke } from './board.ts';

/** A module route's answer, as the records API gives it. */
export type CallAnswer = { ok: true; body: unknown } | { ok: false; status: number; errors: { code: string; params: Record<string, string> }[] };

/** The board's routes for this call's session (the block's `board` calls, with their arguments). */
export type BoardApi = {
  read(): Promise<CallAnswer>;
  stroke(s: { color: number; width: number; points: number[] }): Promise<CallAnswer>;
  clear(): Promise<CallAnswer>;
  drawer(party: string | null): Promise<CallAnswer>;
};

/** A person in the call the animator may let draw: their id (the call's identity) and how the call shows them. */
export type Person = { id: string; label: string };

/** The outline of a stroke as an SVG path (perfect-freehand gives the outline's points). */
function pathOf(points: readonly number[], width: number): string {
  const pts: [number, number][] = [];
  for (let i = 0; i + 1 < points.length; i += 2) pts.push([points[i], points[i + 1]]);
  const outline = getStroke(pts, { size: width, thinning: 0.5, smoothing: 0.5, streamline: 0.5, last: true });
  if (!outline.length) return '';
  const [first, ...rest] = outline;
  return `M${first[0].toFixed(0)} ${first[1].toFixed(0)}${rest.map(([x, y]) => `L${x.toFixed(0)} ${y.toFixed(0)}`).join('')}Z`;
}

/** The browser's own drag of a path under the pointer (or a text selection) would cancel the line under way: stopped
 * on pointer down and on drag start. */
const stopNativeDrag = (e: { preventDefault(): void }) => e.preventDefault();

/** One stroke; drawn again only when it changes (a line under way redraws itself, never the whole board). */
const StrokePath = memo(function StrokePath({ s, pending }: { s: Stroke; pending?: boolean }) {
  return <path d={pathOf(s.points, WIDTHS[s.width])} className={`vc-ink-${s.color}`} data-board-stroke={pending ? 'pending' : 'shown'} />;
});

/** The board's strokes, drawn again only when the board shown changes. */
const Strokes = memo(function Strokes({ strokes }: { strokes: readonly Stroke[] }) {
  return (
    <>
      {strokes.map((st, i) => (
        <StrokePath key={i} s={st} />
      ))}
    </>
  );
});

export function CallBoard({
  api,
  s,
  people,
  onData,
}: {
  api: BoardApi;
  s: (key: string, fallback?: string) => string;
  people: Person[];
  /** Follows the call's messages on the board's topic; returns the unfollow. */
  onData: (fn: (bytes: Uint8Array) => void) => () => void;
}) {
  const [board, setBoard] = useState<Board | null>(null);
  const [gone, setGone] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const [color, setColor] = useState(0);
  const [width, setWidth] = useState(1);
  // The line under way lives in a ref that every pointer event appends to (events can come faster than renders), and
  // the render shows it from a counter: no point between two renders is lost.
  const line = useRef<[number, number][] | null>(null);
  const [, drew] = useState(0);
  const shown = useRef<Board | null>(null);
  const svg = useRef<SVGSVGElement>(null);
  // Every board shown (a read, a change's answer, a message from the call) raises `asked`: a read asked before it
  // and answered after it is older and is dropped, so a late read never brings back a board already replaced.
  const asked = useRef(0);
  const show = useCallback((b: Board | null) => {
    asked.current++;
    shown.current = b;
    setBoard(b);
  }, []);
  const read = useCallback(() => {
    const n = ++asked.current;
    void api.read().then(
      (r) => {
        if (n !== asked.current) return;
        const b = r.ok ? boardOf(r.body) : null;
        // not found: no board for this person (switched off, or a board not kept after the call)
        if (!r.ok && r.status === 404) setGone(true);
        if (b) (setGone(false), show(b));
      },
      () => undefined,
    );
  }, [api, show]);
  useEffect(() => {
    read();
    const timer = setInterval(read, BOARD_POLL_MS);
    const stop = onData((bytes) => {
      const t = told(shown.current, bytes);
      if (t.kind === 'show') show(t.board);
      else if (t.kind === 'read') read();
    });
    return () => {
      clearInterval(timer);
      stop();
    };
  }, [read, onData, show]);
  // Changes answered out of order: an answer older than one already shown is dropped (the newer answer holds it).
  const sent = useRef(0);
  const answeredUpTo = useRef(0);
  const answered = (n: number, r: CallAnswer) => {
    if (n < answeredUpTo.current) return;
    answeredUpTo.current = n;
    if (r.ok) {
      setRefused(null);
      const b = boardOf(r.body);
      if (b) show(b);
      return;
    }
    const why = r.errors[0];
    setRefused(why ? s(`reason.${why.code}`, s('video.board.refused', 'The board did not take this.')).replace('{max}', why.params.max ?? '').replace('{max_points}', why.params.max_points ?? '') : null);
    read();
  };
  const send = (p: Promise<CallAnswer>) => {
    const n = ++sent.current;
    void p.then(
      (r) => answered(n, r),
      () => setRefused(s('video.board.refused', 'The board did not take this.')),
    );
  };
  if (gone || !board) return null;
  const point = (e: React.PointerEvent) => boardPoint(e.clientX, e.clientY, svg.current!.getBoundingClientRect());
  const drawing = board.mayDraw && !board.afterCall;
  const down = (e: React.PointerEvent<SVGSVGElement>) => {
    if (!drawing) return;
    stopNativeDrag(e);
    e.currentTarget.setPointerCapture?.(e.pointerId);
    line.current = [point(e)];
    drew((n) => n + 1);
  };
  const move = (e: React.PointerEvent<SVGSVGElement>) => {
    if (!line.current) return;
    line.current.push(point(e));
    drew((n) => n + 1);
  };
  const up = (e: React.PointerEvent<SVGSVGElement>) => {
    const l = line.current;
    if (!l) return;
    l.push(point(e));
    line.current = null;
    drew((n) => n + 1);
    const points = pointsOf(l);
    if (points) send(api.stroke({ color, width, points }));
  };
  const cancel = () => {
    line.current = null;
    drew((n) => n + 1);
  };
  const pending = line.current ? pointsOf(line.current) : null;
  return (
    <section className="vc-board" aria-label={s('video.board.title', 'Whiteboard')} data-board-may-draw={drawing} data-board-after-call={board.afterCall} data-board-strokes={board.strokes.length}>
      <p role="status">
        {refused ??
          (board.afterCall
            ? s('video.board.after_call', 'The call is over: the board is kept as it was.')
            : drawing
              ? s('video.board.you_draw', 'You may draw.')
              : s('video.board.watch', 'The animator draws; you see the board.'))}
      </p>
      {drawing && (
        <div className="vc-board-tools">
          <div role="group" aria-label={s('video.board.colour', 'Colour')}>
            {Array.from({ length: COLORS }, (_, i) => (
              <button key={i} type="button" className={`vc-swatch vc-ink-${i}`} aria-pressed={color === i} aria-label={`${s('video.board.colour', 'Colour')} ${i + 1}`} onClick={() => setColor(i)} />
            ))}
          </div>
          <div role="group" aria-label={s('video.board.width', 'Line')}>
            {WIDTHS.map((w, i) => (
              <button className="btn" key={w} type="button" aria-pressed={width === i} onClick={() => setWidth(i)}>
                {`${s('video.board.width', 'Line')} ${i + 1}`}
              </button>
            ))}
          </div>
        </div>
      )}
      {board.animator && !board.afterCall && (
        <div className="vc-board-run">
          <button className="btn" type="button" data-board-clear onClick={() => send(api.clear())}>
            {s('video.board.clear', 'Clear the board')}
          </button>
          {board.drawers === 'animator_and_one' && (
            <div role="group" aria-label={s('video.board.who_draws', 'Who may draw')}>
              <button className="btn" type="button" aria-pressed={board.drawer === null} onClick={() => send(api.drawer(null))}>
                {s('video.board.only_me', 'Only me')}
              </button>
              {people.map((p) => (
                <button className="btn" key={p.id} type="button" data-board-let={p.id} aria-pressed={board.drawer === p.id} onClick={() => send(api.drawer(p.id))}>
                  {s('video.board.let', 'Let {who} draw').replace('{who}', p.label)}
                </button>
              ))}
            </div>
          )}
        </div>
      )}
      <svg
        ref={svg}
        className="vc-board-surface"
        viewBox={`0 0 ${SIDE} ${SIDE}`}
        role="img"
        aria-label={s('video.board.surface', 'The board')}
        onPointerDown={down}
        onPointerMove={move}
        onPointerUp={up}
        onPointerCancel={cancel}
        onDragStart={stopNativeDrag}
        style={{ touchAction: drawing ? 'none' : undefined, cursor: drawing ? 'crosshair' : undefined }}
      >
        <rect width={SIDE} height={SIDE} className="vc-board-paper" />
        <Strokes strokes={board.strokes} />
        {pending && <StrokePath s={{ color, width, points: pending }} pending />}
      </svg>
    </section>
  );
}
