// The call's whiteboard logic (row k-call-whiteboard): the board as the server answers it, the messages the server
// sends to the call, and a drawn line made into a stroke the server takes.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { boardOf, boardPoint, MAX_POINTS, pointsOf, SIDE, strokeOf, told, type Board } from '../../web/src/blocks/video-call/board.ts';

const answer = (strokes: unknown[], more: Record<string, unknown> = {}) => ({
  strokes,
  drawer: null,
  drawers: 'animator_and_one',
  may_draw: false,
  animator: false,
  after_call: false,
  ...more,
});
const line = (by = 'p1') => ({ by, color: 1, width: 2, points: [0, 0, 100, 200] });

test("a board is the server's answer, and a stroke that is not one is left out", () => {
  const b = boardOf(answer([line(), { color: 99, width: 0, points: [0, 0] }, { color: 0, width: 0, points: [1, 2, 3] }, { color: 0, width: 0, points: [0, SIDE + 1] }], { may_draw: true, drawer: 'p2' }))!;
  assert.equal(b.strokes.length, 1, 'A STROKE THE SERVER WOULD REFUSE IS SHOWN');
  assert.deepEqual(b.strokes[0], line());
  assert.equal(b.mayDraw, true);
  assert.equal(b.drawer, 'p2');
  assert.equal(boardOf({ strokes: [], drawers: 'someone' }), null, 'AN UNKNOWN DRAWERS SETTING IS SHOWN');
  assert.equal(boardOf(null), null);
  assert.equal(boardOf({ drawers: 'everyone' }), null);
  assert.equal(boardOf(answer([], { may_draw: 'yes' }))!.mayDraw, false, 'ONLY true LETS A PERSON DRAW');
  assert.equal(strokeOf({ color: 0, width: 4, points: [0, 0] }), null, 'AN UNKNOWN WIDTH IS SHOWN');
});

test('a message shows the next stroke, ignores the own one, and reads the board again for anything else', () => {
  const shown: Board = boardOf(answer([line()]))!;
  const msg = (m: unknown) => told(shown, new TextEncoder().encode(JSON.stringify(m)));
  const next = msg({ t: 'stroke', n: 2, stroke: line('p2') });
  assert.equal(next.kind, 'show');
  assert.equal(next.kind === 'show' && next.board.strokes.length, 2, 'THE NEXT STROKE IS NOT SHOWN');
  assert.equal(msg({ t: 'stroke', n: 1, stroke: line() }).kind, 'none', 'A STROKE ALREADY SHOWN IS SHOWN TWICE');
  assert.equal(msg({ t: 'stroke', n: 3, stroke: line() }).kind, 'read', 'A PAGE THAT MISSED A STROKE STAYS BEHIND');
  assert.equal(msg({ t: 'stroke', n: 2, stroke: { color: 0, width: 0, points: [-5, 0] } }).kind, 'read', 'A BAD STROKE FROM THE CALL IS SHOWN');
  const cleared = msg({ t: 'clear', n: 0 });
  assert.equal(cleared.kind === 'show' && cleared.board.strokes.length, 0, 'A CLEARED BOARD STAYS DRAWN');
  assert.equal(msg({ t: 'drawer', n: 1, drawer: 'p2' }).kind, 'read', 'THE PAGE GUESSES WHO MAY DRAW');
  assert.equal(msg({ t: 'other', n: 1 }).kind, 'none');
  assert.equal(told(shown, 'not json').kind, 'none');
  assert.equal(msg({ t: 'stroke', stroke: line() }).kind, 'none', 'A MESSAGE WITHOUT ITS COUNT DOES SOMETHING');
  assert.equal(told(null, JSON.stringify({ t: 'stroke', n: 1, stroke: line() })).kind, 'read', 'A PAGE WITHOUT ITS BOARD SHOWS ONE STROKE AS THE BOARD');
});

test('a drawn line is sent as whole points on the board, without repeats, and never more than the most points', () => {
  assert.deepEqual(pointsOf([[1.4, 2.6], [1.4, 2.6], [-50, SIDE + 50]]), [1, 3, 0, SIDE], 'A POINT OFF THE BOARD IS SENT');
  assert.deepEqual(pointsOf([[5, 5]]), [5, 5], 'a dot is one point');
  assert.equal(pointsOf([[NaN, 1]]), null);
  const long = Array.from({ length: 3000 }, (_, i) => [i, i] as [number, number]);
  const pts = pointsOf(long)!;
  assert.ok(pts.length / 2 <= MAX_POINTS, `A LONG LINE GOES OVER THE MOST POINTS: ${pts.length / 2}`);
  assert.ok(pts.length / 2 > MAX_POINTS / 2, `A LONG LINE IS CUT TO HALF THE POINTS ALLOWED: ${pts.length / 2}`);
  assert.deepEqual(pts.slice(0, 2), [0, 0], 'the line starts where it started');
  assert.deepEqual(pts.slice(-2), [2999, 2999], 'THE LINE LOSES ITS END');
  assert.ok(pointsOf(long, 10)!.length / 2 <= 10);
  assert.deepEqual(boardPoint(150, 300, { left: 100, top: 100, width: 400, height: 400 }), [SIDE / 8, SIDE / 2]);
});
