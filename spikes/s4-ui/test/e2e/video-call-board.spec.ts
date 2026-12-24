// The call's shared whiteboard (row k-call-whiteboard) in three browsers: two people in the call draw, a third who
// joins late sees the same board, and the animator's "Clear" empties it for everyone. Each browser is its own person
// (its own context); the board routes of all three are one stand-in server (`fakeBoard`) keeping one board and the
// server's rules: the animator draws and clears; others draw when the agency lets everyone draw, or once let. The
// LiveKit server is a stand-in that holds the socket (no media here), so the board's updates come from its reads
// (the call's `board` messages are unit-tested: test/unit/video-call-board.test.ts).
import { test, expect, type Browser, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';
import { addCallPage, CALL_PAGE_ID } from '../video-call';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const LAUNCH = {
  ...(process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {}),
  args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'],
};
test.use({ launchOptions: LAUNCH });

type Stroke = { by: string; color: number; width: number; points: number[] };
/** One board for the session, as the server keeps it, with its rules. */
function fakeBoard(drawers: 'animator_and_one' | 'everyone', max = 300) {
  // `holdReadsMs`: each read answers the board as it was when asked, that long later (a slow line); `heldReads` counts
  // the reads under way
  const b = { strokes: [] as Stroke[], drawer: null as string | null, posted: [] as string[], holdReadsMs: 0, heldReads: 0 };
  const mayDraw = (who: string, animator: boolean) => animator || drawers === 'everyone' || b.drawer === who;
  const shown = (who: string, animator: boolean) => ({ strokes: b.strokes, drawer: b.drawer, drawers, may_draw: mayDraw(who, animator), animator, after_call: false });
  return {
    b,
    answer(route: Route, who: string, animator: boolean, what: string) {
      const req = route.request();
      if (req.method() === 'GET' && what === 'board') {
        const then = structuredClone(shown(who, animator));
        if (!b.holdReadsMs) return json(route, 200, then);
        b.heldReads++;
        return new Promise<void>((ok) => setTimeout(ok, b.holdReadsMs)).then(() => (b.heldReads--, json(route, 200, then)));
      }
      const body = req.postDataJSON() ?? {};
      b.posted.push(`${who} ${what}`);
      if (what === 'strokes') {
        if (!mayDraw(who, animator)) return json(route, 403, { code: 'board.not_allowed', params: {}, status: 403 });
        if (b.strokes.length >= max) return json(route, 409, { code: 'board.full', params: { max }, status: 409 });
        b.strokes = [...b.strokes, { by: who, color: body.color, width: body.width, points: body.points }];
      } else if (what === 'clear') {
        if (!animator) return json(route, 403, { code: 'board.not_allowed', params: {}, status: 403 });
        b.strokes = [];
      } else if (what === 'drawer') {
        if (!animator) return json(route, 403, { code: 'board.not_allowed', params: {}, status: 403 });
        b.drawer = body.party_id ?? null;
      }
      return json(route, 200, shown(who, animator));
    },
  };
}

/** A stand-in LiveKit server that takes each socket and holds it (it never answers): the call stays joining. */
async function holdingServer() {
  const http = await import('node:http');
  const server = http.createServer((_req, res) => res.writeHead(404).end());
  server.on('upgrade', () => undefined);
  await new Promise<void>((ok) => server.listen(0, '127.0.0.1', ok));
  const port = (server.address() as { port: number }).port;
  return { url: `ws://127.0.0.1:${port}`, close: () => server.close() };
}

/** A person in the call: their own browser, the call page of session o1, the board routes answered by `board` as them. */
async function person(browser: Browser, who: string, animator: boolean, board: ReturnType<typeof fakeBoard>, lk: string): Promise<{ page: Page; errors: string[] }> {
  const ctx = await browser.newContext();
  const page = await ctx.newPage();
  const files: any = addCallPage(structuredClone(loadTenant(TENANT)));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['tutor'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  let n = 0;
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id, what] = u.pathname.split('/').filter(Boolean);
    if (kind === 'occurrences' && id === 'join') return json(route, 200, { room: { service: 'livekit', url: lk, token: `${who}-${++n}`, screen_share: animator }, closes_at: '2026-12-01T15:15:00Z' });
    if (kind === 'occurrences' && entity === 'o1' && id === 'board') return board.answer(route, who, animator, what ?? 'board');
    if (kind === 'meta') return json(route, 200, meta(entity));
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  const errs: string[] = [];
  page.on('pageerror', (e) => errs.push(e.message));
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=tutor&client=web-1&locale=en#/${CALL_PAGE_ID}?id=o1&report=r1`);
  const r = page.getByRole('region', { name: 'Video call' });
  await expect(r).toHaveAttribute('data-phase', 'ready');
  await r.getByRole('button', { name: 'Join the call' }).click();
  await expect(page.locator('[data-call-dock]')).toHaveAttribute('data-call-dock', 'full');
  return { page, errors: errs };
}

const boardOf = (page: Page) => page.locator('[data-call-dock]').getByRole('region', { name: 'Whiteboard' });

/** A line drawn with the mouse across the board, from (x0, y0) to (x1, y1) in fractions of its size. */
async function draw(page: Page, [x0, y0]: [number, number], [x1, y1]: [number, number]) {
  const box = (await boardOf(page).getByRole('img', { name: 'The board' }).boundingBox())!;
  await page.mouse.move(box.x + x0 * box.width, box.y + y0 * box.height);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) await page.mouse.move(box.x + (x0 + ((x1 - x0) * i) / 8) * box.width, box.y + (y0 + ((y1 - y0) * i) / 8) * box.height);
  await page.mouse.up();
}
const shownStrokes = (page: Page) => boardOf(page).locator('path[data-board-stroke="shown"]');

test('two people draw, a third joining late sees the same board, and clearing empties it for everyone', async ({ browser }) => {
  test.setTimeout(120_000);
  const lk = await holdingServer();
  const board = fakeBoard('everyone');
  try {
    const tutor = await person(browser, 'tutor', true, board, lk.url);
    const pupil = await person(browser, 'pupil', false, board, lk.url);
    // the board is read when the call opens, not at the next slow read
    await expect(boardOf(tutor.page), 'THE BOARD IS NOT READ WHEN THE CALL OPENS').toHaveAttribute('data-board-may-draw', 'true', { timeout: 3_000 });
    await expect(boardOf(pupil.page), 'EVERYONE DOES NOT DRAW').toHaveAttribute('data-board-may-draw', 'true');
    await expect(boardOf(pupil.page).getByRole('button', { name: 'Clear the board' }), 'A PUPIL MAY CLEAR THE BOARD').toHaveCount(0);
    await draw(tutor.page, [0.1, 0.1], [0.6, 0.4]);
    await boardOf(pupil.page).getByRole('button', { name: 'Colour 2' }).click();
    await draw(pupil.page, [0.2, 0.8], [0.8, 0.7]);
    await expect.poll(() => board.b.strokes.map((s) => s.by), { message: 'A STROKE IS NOT SENT' }).toEqual(['tutor', 'pupil']);
    expect(board.b.strokes[1].color, 'THE CHOSEN COLOUR IS NOT SENT').toBe(1);
    expect(board.b.strokes.every((s) => s.points.length >= 2 && s.points.length % 2 === 0 && s.points.every((p) => Number.isInteger(p) && p >= 0 && p <= 10000)), 'A STROKE OFF THE BOARD IS SENT').toBe(true);
    // each sees both strokes: their own from its answer, the other's from the board read again
    for (const p of [tutor.page, pupil.page]) await expect(shownStrokes(p), "ONE DOES NOT SEE THE OTHER'S STROKE").toHaveCount(2, { timeout: 15_000 });
    // a third person joins late: the whole board at once
    const late = await person(browser, 'late', false, board, lk.url);
    await expect(shownStrokes(late.page), 'A LATE ARRIVAL DOES NOT SEE THE BOARD').toHaveCount(2, { timeout: 3_000 });
    const d = (p: Page) => shownStrokes(p).evaluateAll((els) => els.map((e) => `${e.getAttribute('d')} ${e.getAttribute('class')}`));
    expect(await d(late.page), 'THE LATE ARRIVAL SEES ANOTHER BOARD').toEqual(await d(tutor.page));
    // the animator clears: the board is empty for all three
    await boardOf(tutor.page).getByRole('button', { name: 'Clear the board' }).click();
    for (const p of [tutor.page, pupil.page, late.page]) await expect(shownStrokes(p), 'A CLEARED BOARD STAYS DRAWN').toHaveCount(0, { timeout: 15_000 });
    expect([...tutor.errors, ...pupil.errors, ...late.errors]).toEqual([]);
  } finally {
    lk.close();
  }
});

test('a pupil not let draw draws nothing, and a refused stroke says why', async ({ browser }) => {
  const lk = await holdingServer();
  const board = fakeBoard('animator_and_one', 1);
  try {
    const pupil = await person(browser, 'pupil', false, board, lk.url);
    await expect(boardOf(pupil.page), 'A PUPIL DRAWS UNASKED').toHaveAttribute('data-board-may-draw', 'false');
    await expect(boardOf(pupil.page).getByRole('status')).toHaveText('The animator draws; you see the board.');
    await expect(boardOf(pupil.page).getByRole('button', { name: 'Colour 1' })).toHaveCount(0);
    await draw(pupil.page, [0.1, 0.1], [0.5, 0.5]);
    await expect(shownStrokes(pupil.page).or(boardOf(pupil.page).locator('path[data-board-stroke="pending"]')), 'A PUPIL NOT LET DRAW DRAWS').toHaveCount(0);
    const tutor = await person(browser, 'tutor', true, board, lk.url);
    // nobody else in the call (no media here): the animator alone is offered
    await expect(boardOf(tutor.page).getByRole('group', { name: 'Who may draw' }).getByRole('button', { name: 'Only me' })).toHaveAttribute('aria-pressed', 'true');
    await draw(tutor.page, [0.1, 0.1], [0.5, 0.5]);
    await expect(shownStrokes(tutor.page)).toHaveCount(1);
    // the board holds one stroke at most here: the next is refused, and the page says why
    await draw(tutor.page, [0.5, 0.1], [0.9, 0.5]);
    await expect(boardOf(tutor.page).getByRole('status'), 'A REFUSED STROKE SAYS NOTHING').toHaveText('The whiteboard is full: clear it to draw again (at most 1 strokes)');
    await expect(shownStrokes(tutor.page), 'A REFUSED STROKE IS SHOWN').toHaveCount(1);
    // checked last, seconds after the pupil's line: a stroke posted by then would be here
    expect(board.b.posted.filter((p) => p.startsWith('pupil ')), 'A PUPIL NOT LET DRAW SENDS A STROKE').toEqual([]);
    expect([...pupil.errors, ...tutor.errors]).toEqual([]);
  } finally {
    lk.close();
  }
});

test('a line drawn on a nearly full board on a slow computer is sent whole, to where the pointer was let go', async ({ browser }) => {
  test.setTimeout(120_000);
  const lk = await holdingServer();
  const board = fakeBoard('everyone');
  board.b.strokes = Array.from({ length: 290 }, (_, i) => ({ by: 'tutor', color: i % 8, width: 1, points: [100, 30 * i, 9900, 30 * i + 20] }));
  try {
    const tutor = await person(browser, 'tutor', true, board, lk.url);
    await expect(shownStrokes(tutor.page)).toHaveCount(290);
    const cdp = await tutor.page.context().newCDPSession(tutor.page);
    await cdp.send('Emulation.setCPUThrottlingRate', { rate: 4 });
    const box = (await boardOf(tutor.page).getByRole('img', { name: 'The board' }).boundingBox())!;
    const at = (x: number) => [box.x + (x / 10000) * box.width, box.y + box.height / 2] as const;
    await tutor.page.mouse.move(...at(1000));
    await tutor.page.mouse.down();
    // 40 moves in one burst, as a fast hand on a busy page gives them: several arrive before the page draws again
    const surface = boardOf(tutor.page).getByRole('img', { name: 'The board' });
    // and the pointer let go further on than the last move: the line ends where it was let go
    await surface.evaluate(
      (el, { xs, end }) => {
        const ev = (type: string, [x, y]: readonly [number, number]) =>
          el.dispatchEvent(new PointerEvent(type, { clientX: x, clientY: y, pointerId: 1, pointerType: 'mouse', isPrimary: true, buttons: type === 'pointerup' ? 0 : 1, bubbles: true }));
        for (const p of xs) ev('pointermove', p);
        ev('pointerup', end);
      },
      { xs: Array.from({ length: 40 }, (_, i) => at(1000 + (7800 * (i + 1)) / 40)), end: at(9000) },
    );
    await tutor.page.mouse.up();
    await expect.poll(() => board.b.strokes.length, { message: 'THE LINE IS NOT SENT' }).toBe(291);
    const pts = board.b.strokes[290].points;
    expect(Math.abs(pts[pts.length - 2] - 9000), `THE LINE LOSES ITS END: it ends at x=${pts[pts.length - 2]}`).toBeLessThanOrEqual(20);
    expect(pts.length / 2, 'THE LINE LOSES ITS POINTS').toBeGreaterThanOrEqual(30);
    expect(tutor.errors).toEqual([]);
  } finally {
    lk.close();
  }
});

test('a read asked before a change and answered after it does not bring the old board back', async ({ browser }) => {
  test.setTimeout(60_000);
  const lk = await holdingServer();
  const board = fakeBoard('everyone');
  board.b.strokes = [{ by: 'tutor', color: 0, width: 1, points: [100, 100, 9000, 9000] }];
  try {
    const tutor = await person(browser, 'tutor', true, board, lk.url);
    await expect(shownStrokes(tutor.page)).toHaveCount(1);
    // the next slow read is held 2.5 s: the animator clears while it is under way
    board.b.holdReadsMs = 2500;
    await expect.poll(() => board.b.heldReads, { timeout: 10_000 }).toBeGreaterThan(0);
    await boardOf(tutor.page).getByRole('button', { name: 'Clear the board' }).click();
    await expect(shownStrokes(tutor.page)).toHaveCount(0);
    await expect.poll(() => board.b.heldReads, { timeout: 10_000 }).toBe(0);
    await tutor.page.waitForTimeout(300);
    await expect(shownStrokes(tutor.page), 'A LATE READ BRINGS BACK AN OLD BOARD').toHaveCount(0, { timeout: 100 });
    expect(tutor.errors).toEqual([]);
  } finally {
    lk.close();
  }
});
