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

async function setUp(page: Page, join: { status: number; body: unknown }) {
  const files: any = addCallPage(structuredClone(loadTenant(TENANT)));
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
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'occurrences' && id === 'join') return (asked.push(`${route.request().method()} ${u.pathname}`), json(route, join.status, join.body));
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
  return asked;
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
    await setUp(page, join);
    await open(page);
    const r = region(page);
    await expect(r.getByText('The call is not available to you right now.')).toBeVisible();
    await expect(r.getByRole('button', { name: 'Join the call' })).toHaveCount(0);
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
    // the room is joined here, not in another window
    await expect(r.getByRole('button', { name: 'Leave the call' })).toBeVisible();
    await expect.poll(() => opened.filter((o) => o.startsWith('WS ')).length).toBeGreaterThan(0);
    for (const o of opened.filter((o) => o.startsWith('WS '))) {
      const u = new URL(o.slice(3), `ws://127.0.0.1:${port}`);
      expect(u.pathname, o).toMatch(/^\/rtc/);
      expect(u.searchParams.get('access_token'), 'CALL JOINED WITHOUT THE TOKEN OF THE JOIN ROUTE').toBe(token);
    }
    // the stand-in refuses: the page says so and offers another try
    await expect(r.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'failed', { timeout: 30_000 });
    await expect(r.getByText('The call could not be joined.')).toBeVisible();
    await expect(r.getByRole('button', { name: 'Try again' })).toBeVisible();
    await r.getByRole('button', { name: 'Leave the call' }).click();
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
    await expect(r.getByRole('button', { name: 'Join the call' })).toHaveCount(0);
  });
