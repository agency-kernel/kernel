// video-call@1 (f-video-call) in the browser: the device test (Chromium's fake camera and microphone: a preview and a
// level that passes the heard mark), the join button only once the join route answered with a link on a listed host,
// the room in its own window, then after "I have left the call" the report prompt leading to the report page. A
// refused device shows why and still lets the person join; a refused join route shows no join button. The page is
// added to oakridge (test/video-call.ts); the records API and the video host are mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { meta } from './blueprints';
import { DEV, WEB } from './util';
import { signIn } from '../sign-in';
import { addCallPage, CALL_PAGE_ID } from '../video-call';

const TENANT = 'oakridge-tutoring';
const ROOM = 'https://video.example.test/t/room-o1';
const json = (route: Route, status: number, body: unknown) =>
  route.fulfill({
    status,
    contentType: 'application/json',
    body: JSON.stringify(body),
  });

test.use({
  launchOptions: {
    ...(process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {}),
    args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'],
  },
});

async function setUp(page: Page, join: { status: number; body: unknown | ((id: string) => unknown) }, opts: { watch?: boolean } = {}) {
  const files: any = addCallPage(structuredClone(loadTenant(TENANT)));
  // a call page without the watch route (row k-call-guests): a refusal is only "not available"
  if (opts.watch === false) delete files.pages[CALL_PAGE_ID].layout.children[0].props.watch;
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = {
    tenant: TENANT,
    commands: files.tenant.commands,
    cedar: files.cedar,
    rows: files.data,
    api: files.tenant.api,
    queries: files.tenant.queries,
  };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(
      route,
      200,
      compileScreen(bundle, {
        roles: ['tutor'],
        size: size as any,
        client,
        locale: 'en',
        route: parts.pop()!,
      }).doc,
    );
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const asked: string[] = [];
  // k-client-diagnostics: what the page reports (a call that failed), kept apart from what it asks
  const reports: Record<string, unknown>[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'diagnostics') return (reports.push(route.request().postDataJSON()), json(route, 200, { kept: true }));
    if (kind === 'occurrences' && id === 'join')
      return (
        asked.push(`${route.request().method()} ${u.pathname}`),
        json(route, join.status, typeof join.body === 'function' ? join.body(entity) : join.body)
      );
    if (kind === 'meta') return json(route, 200, meta(entity));
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  await page.context().route('https://video.example.test/**', (route) =>
    route.fulfill({
      status: 200,
      contentType: 'text/html',
      body: '<!doctype html><title>Video room</title><h1>Fake video room</h1>',
    }),
  );
  return Object.assign(asked, { reports });
}

async function open(page: Page, base = WEB) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=tutor&client=web-1&locale=en#/${CALL_PAGE_ID}?id=o1&report=r1`);
  return errors;
}
const region = (page: Page) => page.getByRole('region', { name: 'Video call' });

for (const [name, base] of [
  ['build', WEB],
  ['dev server, StrictMode', DEV],
])
  test(`test the devices, join the room in its own window, then the report prompt leads to the report (${name})`, async ({ page }) => {
    // every stream the page is granted, to check each is let go when the person joins
    await page.addInitScript(() => {
      const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
      (window as any).__streams = [];
      navigator.mediaDevices.getUserMedia = async (c?: MediaStreamConstraints) => {
        const st = await real(c);
        (window as any).__streams.push(st);
        return st;
      };
    });
    const asked = await setUp(page, {
      status: 200,
      body: { join_url: ROOM, closes_at: '2026-12-01T15:15:00Z' },
    });
    const errors = await open(page, base);
    const r = region(page);
    await expect(r.locator('[data-device="camera"]')).toHaveAttribute('data-result', 'ok');
    await expect(r.locator('[data-device="microphone"]')).toHaveAttribute('data-result', 'ok');
    await expect(r.getByText('Camera: Working')).toBeVisible();
    // the fake camera plays in the preview; the fake microphone's tone passes the heard mark
    await expect.poll(() => r.locator('video').evaluate((v: HTMLVideoElement) => v.videoWidth)).toBeGreaterThan(0);
    await expect(r.getByText('We can hear you.')).toBeVisible();
    // a retest starts the devices afresh and ends ready again
    await r.getByRole('button', { name: 'Test again' }).click();
    await expect(r.locator('[data-device="camera"]')).toHaveAttribute('data-result', 'ok');
    await expect.poll(() => r.locator('video').evaluate((v: HTMLVideoElement) => v.videoWidth)).toBeGreaterThan(0);
    // the join route is asked once (twice on the dev server: StrictMode runs effects twice)
    expect(new Set(asked)).toEqual(new Set(['GET /v1/occurrences/o1/join']));
    if (base === WEB) expect(asked).toHaveLength(1);
    // the preview still runs once the test is over: the current round's camera and microphone are live, nothing else
    await expect(r).toHaveAttribute('data-phase', 'ready');
    const states = () => page.evaluate(() => ((window as any).__streams as MediaStream[]).flatMap((st) => st.getTracks().map((t) => t.readyState)));
    await expect.poll(async () => (await states()).filter((x) => x === 'live').length).toBe(2);
    const [room] = await Promise.all([page.context().waitForEvent('page'), r.getByRole('button', { name: 'Join the call' }).click()]);
    await room.waitForLoadState();
    expect(room.url()).toBe(ROOM);
    // noopener: the room cannot reach this page
    expect(await room.evaluate(() => window.opener)).toBeNull();
    await expect(r).toHaveAttribute('data-phase', 'in_call');
    // the preview's devices were let go for the room
    await expect(r.locator('video')).toHaveCount(0);
    expect(new Set(await states())).toEqual(new Set(['ended']));
    await expect(r.getByText('Write the report')).toHaveCount(0);
    await r.getByRole('button', { name: 'I have left the call' }).click();
    await expect(r.getByText('How did it go?')).toBeVisible();
    await r.getByRole('button', { name: 'Write the report' }).click();
    await expect(page).toHaveURL(/#\/page\.report\?id=r1$/);
    expect(errors).toEqual([]);
  });

test('a refused camera says why and the person still joins by voice', async ({ page }) => {
  await page.addInitScript(() => {
    const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = (c?: MediaStreamConstraints) => (c?.video ? Promise.reject(new DOMException('no', 'NotAllowedError')) : real(c));
  });
  await setUp(page, { status: 200, body: { join_url: ROOM } });
  await open(page);
  const r = region(page);
  await expect(r.locator('[data-device="camera"]')).toHaveAttribute('data-result', 'denied');
  await expect(r.getByText('Camera: Not allowed: allow it in your browser')).toBeVisible();
  await expect(r.locator('[data-device="microphone"]')).toHaveAttribute('data-result', 'ok');
  await expect(r.getByRole('button', { name: 'Join the call' })).toBeEnabled();
});

for (const join of [
  { status: 404, body: { code: 'record.not_found' } },
  { status: 200, body: { join_url: 'https://elsewhere.example.test/room' } },
  { status: 200, body: { join_url: 'http://video.example.test/room' } },
])
  test(`no join button without an allowed link: ${JSON.stringify(join.body)}`, async ({ page }) => {
    // a refusal on a page with the watch route offers watching (video-call-watch.spec.ts); an answer this page may not
    // use is no refusal: the person is in the call, and watching is not offered
    await setUp(page, join, { watch: join.status !== 404 });
    await open(page);
    const r = region(page);
    await expect(r.getByText('The call is not available to you right now.')).toBeVisible();
    await expect(r.getByRole('button', { name: 'Join the call' })).toHaveCount(0);
    await expect(r.locator('[data-call-watch]'), 'WATCHING OFFERED FOR A JOIN ANSWER THE PAGE MAY NOT USE').toHaveCount(0);
  });

test('a LiveKit room is joined in the page, at the server the join route named, with the token it gave', async ({ page }) => {
  // a stand-in for the LiveKit server: records each socket the page opens, then refuses it (no media server here)
  const http = await import('node:http');
  const opened: string[] = [];
  const server = http.createServer((req, res) => (opened.push(`GET ${req.url}`), res.writeHead(404).end()));
  server.on('upgrade', (req, socket) => (opened.push(`WS ${req.url}`), socket.destroy()));
  await new Promise<void>((ok) => server.listen(0, '127.0.0.1', ok));
  const port = (server.address() as { port: number }).port;
  try {
    const token = 'token-of-the-tutor';
    const asked = await setUp(page, {
      status: 200,
      body: { room: { service: 'livekit', url: `ws://127.0.0.1:${port}`, token }, closes_at: '2026-12-01T15:15:00Z' },
    });
    const errors = await open(page);
    const r = region(page);
    await expect(r).toHaveAttribute('data-phase', 'ready');
    const popups: string[] = [];
    page.context().on('page', (p) => popups.push(p.url()));
    await r.getByRole('button', { name: 'Join the call' }).click();
    await expect(r).toHaveAttribute('data-phase', 'in_call');
    // the room is joined here, not in another window: the app frame's call dock lies over the call page's place
    const dock = page.locator('[data-call-dock]');
    await expect(dock).toHaveAttribute('data-call-dock', 'full');
    await expect(dock.getByRole('button', { name: 'Leave the call' })).toBeVisible();
    await expect.poll(() => opened.filter((o) => o.startsWith('WS ')).length).toBeGreaterThan(0);
    for (const o of opened.filter((o) => o.startsWith('WS '))) {
      const u = new URL(o.slice(3), `ws://127.0.0.1:${port}`);
      expect(u.pathname, o).toMatch(/^\/rtc/);
      expect(u.searchParams.get('access_token'), 'CALL JOINED WITHOUT THE TOKEN OF THE JOIN ROUTE').toBe(token);
    }
    // the stand-in refuses: the page says so and offers another try
    await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'failed', { timeout: 30_000 });
    await expect(dock.getByText('The call could not be joined.')).toBeVisible();
    await expect(dock.getByRole('button', { name: 'Try again' })).toBeVisible();
    // k-client-diagnostics: the failed join is reported once, with the provider's code, never the room's token
    await expect.poll(() => asked.reports.length, 'DIAGNOSTICS: A FAILED JOIN IS REPORTED').toBe(1);
    const [report] = asked.reports;
    expect(report, 'DIAGNOSTICS: A FAILED JOIN IS REPORTED').toMatchObject({
      kind: 'call',
      client: 'web',
      call_step: 'join',
      route: CALL_PAGE_ID.replace(/_/g, '-'),
    });
    expect(report.call_code, "DIAGNOSTICS: THE PROVIDER'S REASON IS REPORTED").toBe('serverunreachable');
    expect(JSON.stringify(report), 'DIAGNOSTICS: NO TOKEN IN A REPORT').not.toContain(token);
    await dock.getByRole('button', { name: 'Leave the call' }).click();
    await expect(dock).toHaveCount(0);
    await expect(r.getByText('How did it go?')).toBeVisible();
    expect(popups).toEqual([]);
    expect(new Set(asked)).toEqual(new Set(['GET /v1/occurrences/o1/join']));
    expect(errors).toEqual([]);
  } finally {
    server.close();
  }
});

for (const room of [
  { service: 'livekit', url: 'wss://elsewhere.example.test', token: 't' },
  { service: 'livekit', url: 'ws://video.example.test', token: 't' },
  { service: 'livekit', url: 'wss://video.example.test' },
])
  test(`no join button without an allowed LiveKit room: ${JSON.stringify(room)}`, async ({ page }) => {
    await setUp(page, { status: 200, body: { room } });
    await open(page);
    const r = region(page);
    await expect(r.getByText('The call is not available to you right now.')).toBeVisible();
    await expect(r.locator('[data-call-watch]'), 'WATCHING OFFERED FOR A JOIN ANSWER THE PAGE MAY NOT USE').toHaveCount(0);
    await expect(r.getByRole('button', { name: 'Join the call' })).toHaveCount(0);
  });

/** A stand-in for the LiveKit server that takes each socket and keeps it open (it never answers): a call stays
 * joining. `sockets` lists each socket's token and whether it is still open. */
async function holdingServer() {
  const http = await import('node:http');
  const sockets: { token: string; open: boolean }[] = [];
  const server = http.createServer((_req, res) => res.writeHead(404).end());
  server.on('upgrade', (req, socket) => {
    const s = { token: new URL(req.url ?? '', 'ws://x').searchParams.get('access_token') ?? '', open: true };
    sockets.push(s);
    socket.on('close', () => (s.open = false));
  });
  await new Promise<void>((ok) => server.listen(0, '127.0.0.1', ok));
  const port = (server.address() as { port: number }).port;
  // like the join route, a new token on every answer
  let n = 0;
  const join = {
    status: 200,
    body: (id: string) => ({ room: { service: 'livekit', url: `ws://127.0.0.1:${port}`, token: `${id}-${++n}` }, closes_at: '2026-12-01T15:15:00Z' }),
  };
  return { sockets, join, close: () => server.close() };
}

test('the call stays up while the person opens three other pages, and only leaving ends it', async ({ page }) => {
  const lk = await holdingServer();
  try {
    await setUp(page, lk.join);
    const errors = await open(page);
    const r = region(page);
    await expect(r).toHaveAttribute('data-phase', 'ready');
    await r.getByRole('button', { name: 'Join the call' }).click();
    const dock = page.locator('[data-call-dock]');
    await expect(dock).toHaveAttribute('data-call-dock', 'full');
    await expect.poll(() => lk.sockets.length).toBe(1);
    const mount = await dock.locator('[data-call-live]').getAttribute('data-call-mount');
    // three page changes: the call goes on in the small window, the same room, its one connection still open
    for (const hash of ['#/page.home', '#/page.report?id=r1', '#/page.home']) {
      await page.evaluate((h) => (window.location.hash = h), hash);
      await expect(r).toHaveCount(0);
      await expect(dock, 'CALL ENDED BY LEAVING ITS PAGE').toHaveAttribute('data-call-dock', 'mini');
      await expect(dock.locator('[data-call-live]'), 'CALL DROPPED BY A PAGE CHANGE').toHaveAttribute('data-call-mount', mount!);
    }
    // back to the call: the page asks the join route again (a new token), and still shows the same call at full size
    await dock.getByRole('button', { name: 'Back to the call' }).click();
    await expect(r).toHaveAttribute('data-phase', 'in_call');
    await expect(dock).toHaveAttribute('data-call-dock', 'full');
    await expect(dock.locator('[data-call-live]'), 'CALL REJOINED WHEN ITS PAGE WAS OPENED AGAIN').toHaveAttribute('data-call-mount', mount!);
    expect(
      lk.sockets.map((s) => s.open),
      'CALL REJOINED WHEN ITS PAGE WAS OPENED AGAIN',
    ).toEqual([true]);
    // leaving from the small window ends it: the dock goes, and the call page offers a new call (devices first)
    await page.evaluate(() => (window.location.hash = '#/page.home'));
    await expect(dock).toHaveAttribute('data-call-dock', 'mini');
    await dock.getByRole('button', { name: 'Leave the call' }).click();
    await expect(dock).toHaveCount(0);
    await page.evaluate((h) => (window.location.hash = h), `#/${CALL_PAGE_ID}?id=o1&report=r1`);
    await expect(r, 'CALL STILL UP AFTER LEAVING').toHaveAttribute('data-phase', /check|ready/);
    await expect(dock).toHaveCount(0);
    expect(errors).toEqual([]);
  } finally {
    lk.close();
  }
});

test('with another version deployed, the call stays up through page changes; the page change after it loads the new one', async ({ page }) => {
  const lk = await holdingServer();
  try {
    await setUp(page, lk.join);
    // k-deploy-refresh: once the call is up, the server serves another version of this app than the tab's
    const all = await (await page.request.get(`${WEB}/clients.json`)).json();
    let deployed: string | null = null;
    await page.route('**/clients.json', (route) =>
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify(all.map((c: any) => (c.id === 'web-1' && deployed ? { ...c, app_version: deployed } : c))),
      }),
    );
    await page.clock.install();
    await open(page);
    const r = region(page);
    await expect(r).toHaveAttribute('data-phase', 'ready');
    await r.getByRole('button', { name: 'Join the call' }).click();
    const dock = page.locator('[data-call-dock]');
    await expect(dock).toHaveAttribute('data-call-dock', 'full');
    deployed = '9.9.9';
    await page.clock.fastForward(31_000);
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await expect.poll(() => page.evaluate(() => (window as any).__s4deploy?.newer === true), 'the tab learns the version deployed').toBe(true);
    await expect(dock).toHaveAttribute('data-call-dock', 'full');
    await page.evaluate(() => ((window as any).__drawnHere = true));
    for (const hash of ['#/page.home', '#/page.report?id=r1']) {
      await page.evaluate((h) => (window.location.hash = h), hash);
      await expect(dock, 'DEPLOY UI: A PAGE CHANGE ENDS THE CALL UNDER WAY').toHaveAttribute('data-call-dock', 'mini');
    }
    expect(await page.evaluate(() => (window as any).__drawnHere === true), 'DEPLOY UI: A PAGE CHANGE ENDS THE CALL UNDER WAY').toBe(true);
    await dock.getByRole('button', { name: 'Leave the call' }).click();
    await expect(dock).toHaveCount(0);
    const load = page.waitForEvent('load', { timeout: 5000 }).then(
      () => true,
      () => false,
    );
    await page.evaluate(() => (window.location.hash = '#/page.home'));
    expect(await load, 'DEPLOY UI: THE PAGE CHANGE AFTER THE CALL KEEPS THE OLD VERSION').toBe(true);
  } finally {
    lk.close();
  }
});

test('an app grown too old during a call is told at once, and asked to update only once the call is left', async ({ page }) => {
  const lk = await holdingServer();
  try {
    await setUp(page, lk.join);
    let oldest = '0.0.0';
    await page.route('**/v1/me/client', (route) =>
      route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ min_version: { web: oldest, ios: '0.0.0', android: '0.0.0' } }) }),
    );
    await page.clock.install();
    await open(page);
    const r = region(page);
    await r.getByRole('button', { name: 'Join the call' }).click();
    const dock = page.locator('[data-call-dock]');
    await expect(dock).toHaveAttribute('data-call-dock', 'full');
    oldest = '99.0.0';
    await page.clock.fastForward(31_000);
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await expect(page.locator('[data-deploy="too-old"]')).toBeVisible();
    await page.waitForTimeout(300);
    await expect(page.locator('[data-deploy="update"]'), 'DEPLOY UI: THE UPDATE IS ASKED DURING A CALL').toHaveCount(0);
    await page.evaluate(() => (window.location.hash = '#/page.home'));
    await expect(dock).toHaveAttribute('data-call-dock', 'mini');
    await page.waitForTimeout(300);
    await expect(page.locator('[data-deploy="update"]'), 'DEPLOY UI: THE UPDATE IS ASKED DURING A CALL').toHaveCount(0);
    await dock.getByRole('button', { name: 'Leave the call' }).click();
    await expect(page.locator('[data-deploy="update"]'), 'DEPLOY UI: THE UPDATE IS NEVER ASKED ONCE THE CALL IS LEFT').toBeVisible();
  } finally {
    lk.close();
  }
});

test("another session's call page never takes the call under way, and a page that fails to load keeps it", async ({ page }) => {
  const lk = await holdingServer();
  try {
    await setUp(page, lk.join);
    const errors = await open(page);
    const r = region(page);
    await expect(r).toHaveAttribute('data-phase', 'ready');
    await r.getByRole('button', { name: 'Join the call' }).click();
    const dock = page.locator('[data-call-dock]');
    await expect(dock).toHaveAttribute('data-call-dock', 'full');
    await expect.poll(() => lk.sockets.length).toBe(1);
    const mount = await dock.locator('[data-call-live]').getAttribute('data-call-mount');
    // straight to o2's call page (only the address's arguments change): o2 starts afresh, o1's call goes on small
    await page.evaluate((h) => (window.location.hash = h), `#/${CALL_PAGE_ID}?id=o2&report=r2`);
    await expect(r).toHaveAttribute('data-phase', /check|ready/);
    await expect(dock, "ONE SESSION'S ROOM UNDER ANOTHER'S PAGE").toHaveAttribute('data-call-dock', 'mini');
    await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-mount', mount!);
    expect(lk.sockets.map((s) => s.token)).toEqual(['o1-1']);
    await dock.getByRole('button', { name: 'Back to the call' }).click();
    await expect.poll(() => page.evaluate(() => window.location.hash)).toContain('id=o1');
    await expect(dock).toHaveAttribute('data-call-dock', 'full');
    // a page that fails to load (the app shows its error state) keeps the call
    await page.route(`**/docs/${TENANT}/**`, (route) => route.fulfill({ status: 500, body: 'down' }));
    await page.evaluate(() => (window.location.hash = '#/page.calendar'));
    await expect(page.locator('.app[data-state="error"]')).toBeVisible();
    await expect(dock.locator('[data-call-live]'), 'CALL ENDED BY A PAGE THAT FAILED TO LOAD').toHaveAttribute('data-call-mount', mount!);
    await expect(dock).toHaveAttribute('data-call-dock', 'mini');
    expect(lk.sockets.map((s) => s.open)).toEqual([true]);
    expect(errors).toEqual([]);
  } finally {
    lk.close();
  }
});

/** Puts stand-in cameras in the call's grid (the stand-in server sends none): `w` x `h` each, the own one first. */
async function cameras(page: Page, sizes: [number, number][]) {
  await page.locator('[data-call-dock] .vc-grid').evaluate((grid, sizes) => {
    sizes.forEach(([w, h], i) => {
      const v = document.createElement('video');
      v.width = w;
      v.height = h;
      v.style.aspectRatio = `${w} / ${h}`;
      if (i === 0) v.dataset.own = '';
      grid.appendChild(v);
    });
  }, sizes);
}

/** Each bottom tab is the top element at its centre: nothing covers the navigation. */
async function tabsFree(page: Page, message: string) {
  const tabs = page.locator('.nav-bottom-tabs').getByRole('link');
  await expect(tabs.first()).toBeVisible();
  const covered = await tabs.evaluateAll(
    (els) =>
      els.filter((el) => {
        const r = el.getBoundingClientRect();
        const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return !(top && el.contains(top));
      }).length,
  );
  expect(covered, message).toBe(0);
}

/** The small window's buttons lie inside the screen and answer a click. */
async function miniReachable(page: Page) {
  const dock = page.locator('[data-call-dock]');
  await expect(dock).toHaveAttribute('data-call-dock', 'mini');
  const vh = page.viewportSize()!.height;
  for (const name of ['Back to the call', 'Leave the call']) {
    const b = (await dock.getByRole('button', { name }).boundingBox())!;
    expect(b.y >= 0 && b.y + b.height <= vh, `CALL WINDOW BUTTON OFF THE SCREEN: ${name} at y ${Math.round(b.y)}`).toBe(true);
  }
}

test('the small call window keeps its buttons on the screen with four cameras', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  const lk = await holdingServer();
  try {
    await setUp(page, lk.join);
    await open(page);
    const r = region(page);
    await r.getByRole('button', { name: 'Join the call' }).click();
    await expect(page.locator('[data-call-dock]')).toHaveAttribute('data-call-dock', 'full');
    await cameras(page, [
      [1280, 720],
      [1280, 720],
      [1280, 720],
      [1280, 720],
      [1280, 720],
    ]);
    await page.evaluate(() => (window.location.hash = '#/page.home'));
    await miniReachable(page);
    await page.locator('[data-call-dock]').getByRole('button', { name: 'Back to the call' }).click({ timeout: 5000 });
    await expect(r).toHaveAttribute('data-phase', 'in_call');
  } finally {
    lk.close();
  }
});

test.describe('on a phone', () => {
  test.use({ viewport: { width: 375, height: 700 } });
  test('the small call window leaves the bottom tabs free and keeps its buttons on the screen', async ({ page }) => {
    const lk = await holdingServer();
    try {
      await setUp(page, lk.join);
      await open(page);
      const r = region(page);
      await expect(r).toHaveAttribute('data-phase', 'ready');
      await r.getByRole('button', { name: 'Join the call' }).click();
      const dock = page.locator('[data-call-dock]');
      await expect(dock).toHaveAttribute('data-call-dock', 'full');
      // the own camera and one other person on a portrait phone
      await cameras(page, [
        [1280, 720],
        [720, 1280],
      ]);
      await page.evaluate(() => (window.location.hash = '#/page.home'));
      await miniReachable(page);
      const tabs = page.locator('.nav-bottom-tabs').getByRole('link');
      const box = (await dock.boundingBox())!;
      for (const tab of await tabs.all()) {
        const t = (await tab.boundingBox())!;
        expect(box.y + box.height <= t.y || t.x + t.width <= box.x, 'CALL WINDOW OVER THE TABS').toBe(true);
      }
      await tabsFree(page, 'CALL WINDOW OVER THE TABS');
      await tabs.nth(1).click({ timeout: 5000 });
      await expect(dock).toHaveAttribute('data-call-dock', 'mini');
      await dock.getByRole('button', { name: 'Back to the call' }).click({ timeout: 5000 });
      await expect(r).toHaveAttribute('data-phase', 'in_call');
    } finally {
      lk.close();
    }
  });

  for (const vp of [
    { width: 375, height: 700 },
    { width: 390, height: 844 },
  ])
    test(`the full-size call leaves the bottom tabs free at ${vp.width} x ${vp.height}`, async ({ page }) => {
      await page.setViewportSize(vp);
      const lk = await holdingServer();
      try {
        await setUp(page, lk.join);
        await open(page);
        const r = region(page);
        await r.getByRole('button', { name: 'Join the call' }).click();
        await expect(page.locator('[data-call-dock]')).toHaveAttribute('data-call-dock', 'full');
        await cameras(page, [
          [1280, 720],
          [720, 1280],
        ]);
        await tabsFree(page, 'FULL-SIZE CALL OVER THE TABS');
        await page.locator('.nav-bottom-tabs').getByRole('link').nth(1).click({ timeout: 5000 });
        await expect(page.locator('[data-call-dock]')).toHaveAttribute('data-call-dock', 'mini');
      } finally {
        lk.close();
      }
    });
});

test('the call page buttons are the shared button, as in every other block (row k-call-page-buttons)', async ({ page }) => {
  // a stand-in LiveKit server that refuses the socket, so the call's own buttons show without a media server
  const http = await import('node:http');
  const server = http.createServer((_req, res) => res.writeHead(404).end());
  server.on('upgrade', (_req, socket) => socket.destroy());
  await new Promise<void>((ok) => server.listen(0, '127.0.0.1', ok));
  const port = (server.address() as { port: number }).port;
  try {
    await setUp(page, { status: 200, body: { room: { service: 'livekit', url: `ws://127.0.0.1:${port}`, token: 't' }, closes_at: '2026-12-01T15:15:00Z' } });
    await open(page);
    const r = region(page);
    await expect(r).toHaveAttribute('data-phase', 'ready');
    const bare = (where: import('@playwright/test').Locator) =>
      where
        .locator('button:visible')
        .evaluateAll((bs) => bs.filter((b) => !b.classList.contains('btn')).map((b) => b.textContent?.trim() || b.outerHTML.slice(0, 80)));
    expect(await bare(r), 'A CALL PAGE BUTTON IS A BARE BROWSER BUTTON').toEqual([]);
    // the main action has the agency's primary look, not the browser's grey
    const join = r.getByRole('button', { name: 'Join the call' });
    const brand = await r.evaluate((e) => getComputedStyle(e).getPropertyValue('--color-brand-primary').trim());
    const rgb = await page.evaluate(
      (c) => ((d) => ((d.style.color = c), document.body.append(d), getComputedStyle(d).color))(document.createElement('i')),
      brand,
    );
    expect(await join.evaluate((b) => getComputedStyle(b).backgroundColor), 'THE CALL’S MAIN BUTTON HAS NOT THE PRIMARY LOOK').toBe(rgb);
    // a busy button looks busy: the shared button's disabled look (the browser's own grey is overridden by .btn)
    const off = await page.evaluate(() => {
      const b = document.createElement('button');
      b.className = 'btn';
      b.disabled = true;
      document.body.append(b);
      const c = getComputedStyle(b);
      const look = [c.opacity, c.cursor];
      b.remove();
      return look;
    });
    expect(off, 'A DISABLED SHARED BUTTON LOOKS CLICKABLE').toEqual(['0.45', 'not-allowed']);
    await join.click();
    const dock = page.locator('[data-call-dock]');
    await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'failed', { timeout: 30_000 });
    await expect(dock.getByRole('button', { name: 'Try again' })).toBeVisible();
    expect(await bare(dock), 'A CALL DOCK BUTTON IS A BARE BROWSER BUTTON').toEqual([]);
  } finally {
    server.close();
  }
});
