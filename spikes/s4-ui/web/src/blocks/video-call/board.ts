// The call's shared whiteboard (row k-call-whiteboard), its logic shared by the renderer and the unit tests: the board
// as the server answers it, the messages the server sends to the call when it accepts a change, and a drawn line made
// into a stroke the server takes. No I/O here. The server decides who draws, clears and chooses who draws; the page
// only shows what it answered, and a message tells it at most to show a stroke or to read the board again.

/** The board's square: points lie on 0..SIDE in both directions (the server refuses any other). */
export const SIDE = 10000;
/** How many colours a stroke may take (the server's `color` is an index; each is the `vc-ink-<index>` class of
 * styles.css, the same ink on every screen and in every scheme: the board's, not the theme's). */
export const COLORS = 8;
/** The widths a stroke may take, in board units (`width` is an index into these). */
export const WIDTHS = [30, 60, 120, 240] as const;
/** The most points the page sends in one stroke: the registry's default `video.board.max_points` (a lower setting
 * refuses the stroke, and the page says so). */
export const MAX_POINTS = 500;
/** How often the board is read again while the call lasts, in case a message from the call was lost (a page that
 * missed one also reads it again at once, from the message's count). */
export const BOARD_POLL_MS = 5000;

export type Drawers = 'animator' | 'animator_and_one' | 'everyone';
export type Stroke = { by?: string; color: number; width: number; points: number[] };
export type Board = {
  strokes: Stroke[];
  /** The one person the animator let draw, or null. */
  drawer: string | null;
  drawers: Drawers;
  /** Whether this person may draw now. */
  mayDraw: boolean;
  /** Whether this person runs the board (clears it, chooses who draws). */
  animator: boolean;
  /** The call is over: the board is read-only. */
  afterCall: boolean;
};

const DRAWERS: readonly string[] = ['animator', 'animator_and_one', 'everyone'];

/** A stroke as the server keeps it, or null: whole points on the square, a known colour and width. */
export function strokeOf(v: unknown): Stroke | null {
  if (!v || typeof v !== 'object') return null;
  const { by, color, width, points } = v as Record<string, unknown>;
  if (!Number.isInteger(color) || (color as number) < 0 || (color as number) >= COLORS) return null;
  if (!Number.isInteger(width) || (width as number) < 0 || (width as number) >= WIDTHS.length) return null;
  if (!Array.isArray(points) || points.length < 2 || points.length % 2 !== 0) return null;
  if (!points.every((p) => Number.isInteger(p) && p >= 0 && p <= SIDE)) return null;
  return { ...(typeof by === 'string' ? { by } : {}), color: color as number, width: width as number, points: points as number[] };
}

/** The board of a read (or of a change's answer), or null when it is not one: a stroke that is not one is left out. */
export function boardOf(body: unknown): Board | null {
  if (!body || typeof body !== 'object') return null;
  const b = body as Record<string, unknown>;
  if (!Array.isArray(b.strokes) || typeof b.drawers !== 'string' || !DRAWERS.includes(b.drawers)) return null;
  return {
    strokes: b.strokes.map(strokeOf).filter((s): s is Stroke => s !== null),
    drawer: typeof b.drawer === 'string' ? b.drawer : null,
    drawers: b.drawers as Drawers,
    mayDraw: b.may_draw === true,
    animator: b.animator === true,
    afterCall: b.after_call === true,
  };
}

/** What a message from the call asks of the page: show a board (one stroke more, or cleared), or read the board
 * again (the drawer changed, the page missed a message, or the message is not one the page knows). */
export type Told = { kind: 'show'; board: Board } | { kind: 'read' } | { kind: 'none' };

/**
 * A message the server sent to the call (`{t, n, ...}`, `n` the board's strokes after the change), applied to the
 * board shown. A stroke is shown when it is the next one; a stroke already shown (the page's own, from its answer) is
 * nothing to do; anything else reads the board again, so a lost message never leaves a page behind for long. Bytes
 * that are not such a message do nothing.
 */
export function told(shown: Board | null, bytes: Uint8Array | string): Told {
  let m: any;
  try {
    m = JSON.parse(typeof bytes === 'string' ? bytes : new TextDecoder().decode(bytes));
  } catch {
    return { kind: 'none' };
  }
  if (!m || typeof m !== 'object' || !Number.isInteger(m.n) || m.n < 0) return { kind: 'none' };
  if (!shown) return { kind: 'read' };
  const have = shown.strokes.length;
  switch (m.t) {
    case 'stroke': {
      const s = strokeOf(m.stroke);
      if (s && m.n === have + 1) return { kind: 'show', board: { ...shown, strokes: [...shown.strokes, s] } };
      if (s && m.n === have) return { kind: 'none' };
      return { kind: 'read' };
    }
    case 'clear':
      return m.n === 0 ? { kind: 'show', board: { ...shown, strokes: [] } } : { kind: 'read' };
    case 'drawer':
      // who may draw changed: whether this person may is the server's answer, never the page's guess
      return { kind: 'read' };
    default:
      return { kind: 'none' };
  }
}

/**
 * A line drawn on the board (points in board units, as the pointer gave them) as the points of a stroke: rounded and
 * kept on the square, the points that repeat the last one dropped, and at most `max` points (every other point dropped
 * until it fits, the last one always kept). Null when less than one point is left.
 */
export function pointsOf(line: readonly (readonly [number, number])[], max = MAX_POINTS): number[] | null {
  const clamp = (v: number) => Math.max(0, Math.min(SIDE, Math.round(v)));
  let pts: [number, number][] = [];
  for (const [x, y] of line) {
    if (!Number.isFinite(x) || !Number.isFinite(y)) continue;
    const p: [number, number] = [clamp(x), clamp(y)];
    const last = pts[pts.length - 1];
    if (!last || last[0] !== p[0] || last[1] !== p[1]) pts.push(p);
  }
  if (!pts.length) return null;
  // `max` counts points (x, y pairs), as the server's `video.board.max_points` does
  const most = Math.max(1, Math.floor(max));
  while (pts.length > most) {
    const end = pts[pts.length - 1];
    pts = pts.filter((_, i) => i % 2 === 0);
    if (pts[pts.length - 1] !== end) pts[pts.length - 1] = end;
  }
  return pts.flat();
}

/** A point of a pointer event on the board's element, in board units. */
export function boardPoint(clientX: number, clientY: number, box: { left: number; top: number; width: number; height: number }): [number, number] {
  return [((clientX - box.left) / (box.width || 1)) * SIDE, ((clientY - box.top) / (box.height || 1)) * SIDE];
}
