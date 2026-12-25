// Watching a call (row k-call-guests): a coordinator not in the session's call gets "Watch the call" in place of the
// device test, the watch route is asked only on that click (each answer with a room is a recorded watch), and the call
// is watched with nothing turned on; the people in the call are told while a watcher is there. The LiveKit client is
// the stand-in served in place of its chunk (`fake-livekit.ts`); the routes are stand-ins answering as the server.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';
import { addCallPage, CALL_PAGE_ID } from '../video-call';
import { FAKE_LIVEKIT } from './fake-livekit';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
test.use({
  timezoneId: 'UTC',
  launchOptions: {
    ...(process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {}),
    args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'],
  },
});

type Watch = (n: number) => [number, unknown];
const WATCHER_ROOM = (shown = true) => ({
  room: { service: 'livekit', url: 'ws://127.0.0.1:7880', token: 'coord-1', watcher: true, shown, reconnect: { attempts: 3 }, expires_at: '2026-12-01T15:00:00Z' },
  closes_at: '2026-12-01T15:15:00Z',
});

const PARTICIPANT_ROOM = {
  room: { service: 'livekit', url: 'ws://127.0.0.1:7880', token: 'tutor-1', screen_share: true, reconnect: { attempts: 3 }, controls: ['people', 'raise_hand'], backgrounds: [], hands: [], hands_version: 1 },
  closes_at: '2026-12-01T15:15:00Z',
};

/** The call page of session o1 as `role`. The join route gives the coordinator nothing (not in the call: not found)
 * and the tutor what `join` says (their room by default); the watch route answers as `watch` says, and each request to it is counted. */
async function open(page: Page, role: 'coordinator' | 'tutor', watch: Watch = () => [200, WATCHER_ROOM()], join: Watch = () => [200, PARTICIPANT_ROOM]) {
  const asked = { watch: 0, join: 0, board: 0, hand: 0 };
  const files: any = addCallPage(structuredClone(loadTenant(TENANT)));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  await page.route('**/assets/livekit-client*.js*', (route) =>
    new URL(route.request().url()).search === '?real' ? route.fallback() : route.fulfill({ status: 200, contentType: 'text/javascript', body: FAKE_LIVEKIT }),
  );
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: [role], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'occurrences' && entity === 'o1' && id === 'watch') {
      const [status, body] = watch(++asked.watch);
      return json(route, status, body);
    }
    if (kind === 'occurrences' && id === 'join') {
      asked.join++;
      if (role === 'coordinator') return json(route, 404, { code: 'record.not_found' });
      const [status, body] = join(asked.join);
      return json(route, status, body);
    }
    if (kind === 'occurrences' && id === 'board') {
      asked.board++;
      return json(route, 404, { code: 'record.not_found' });
    }
    if (kind === 'meta') return json(route, 200, meta(entity));
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  const errs: string[] = [];
  page.on('pageerror', (e) => errs.push(e.message));
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=${role}&client=web-1&locale=en#/${CALL_PAGE_ID}?id=o1&report=r1`);
  return { region: page.getByRole('region', { name: 'Video call' }), dock: page.locator('[data-call-dock]'), asked, errors: errs };
}

const calls = (page: Page) => page.evaluate(() => ((window as any).__lk?.calls ?? []) as unknown[][]);

test('staff not in the call watch it on their click only, with nothing turned on and no controls', async ({ page }) => {
  const { region, dock, asked, errors } = await open(page, 'coordinator');
  const offer = region.locator('[data-call-watch]');
  await expect(offer).toContainText('each watch is recorded');
  await expect(region.locator('.vc-check'), 'STAFF NOT IN THE CALL GET THE DEVICE TEST').toHaveCount(0);
  await expect(region.getByRole('button', { name: 'Join the call' })).toHaveCount(0);
  await page.waitForTimeout(300);
  expect(asked.watch, 'THE WATCH ROUTE IS ASKED WITHOUT THE CLICK (a watch recorded for opening the page)').toBe(0);
  await offer.getByRole('button', { name: 'Watch the call' }).click();
  await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined');
  expect(asked.watch).toBe(1);
  expect((await calls(page))[0]).toEqual(['connect', 'ws://127.0.0.1:7880', 'coord-1']);
  await expect(dock.locator('[data-call-watching]')).toHaveAttribute('data-call-watching', 'shown');
  await expect(dock.locator('[data-call-watching]')).toContainText('the people in the call are told');
  // nothing is turned on, and only leaving is offered
  await page.waitForTimeout(300);
  expect((await calls(page)).filter((c) => c[0] === 'microphone' || c[0] === 'camera'), 'A WATCHER TURNS ON A CAMERA OR MICROPHONE').toEqual([]);
  for (const name of ['Mute', 'Turn the camera off', 'Share screen', 'Raise hand'])
    await expect(dock.getByRole('button', { name }), `A WATCHER GETS "${name.toUpperCase()}"`).toHaveCount(0);
  await expect(dock.getByRole('region', { name: 'Call controls' }), 'A WATCHER GETS THE CALL CONTROLS').toHaveCount(0);
  expect(asked.board, 'A WATCHER ASKS FOR THE BOARD').toBe(0);
  // stopping: the watch part again, said; a new watch is a new request (recorded again)
  await dock.getByRole('button', { name: 'Stop watching' }).click();
  await expect(region.locator('[data-call-watch]')).toContainText('You stopped watching.');
  await expect(region.locator('[data-call-report]'), 'A WATCHER GETS THE REPORT PROMPT').toHaveCount(0);
  await region.getByRole('button', { name: 'Watch the call' }).click();
  await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined');
  expect(asked.watch).toBe(2);
  expect(asked.join, 'the join route is asked once, on opening').toBe(1);
  expect(errors).toEqual([]);
});

test('a hidden watcher is told so; before the window and when refused, the page says it', async ({ page }) => {
  const answers: Watch = (n) => (n === 1 ? [200, { opens_at: '2026-12-01T13:50:00Z' }] : n === 2 ? [404, { code: 'record.not_found' }] : [200, WATCHER_ROOM(false)]);
  const { region, dock, errors } = await open(page, 'coordinator', answers);
  const button = region.getByRole('button', { name: 'Watch the call' });
  await button.click();
  await expect(region.locator('[data-call-watch-said]')).toHaveText('You may watch from 01:50 PM.');
  await expect(dock.locator('[data-call-live]'), 'A WATCH BEFORE THE WINDOW JOINS').toHaveCount(0);
  await button.click();
  await expect(region.locator('[data-call-watch-said]')).toHaveText('You may not watch this call right now.');
  await button.click();
  await expect(dock.locator('[data-call-watching]'), 'A HIDDEN WATCHER IS TOLD THEY ARE SHOWN').toHaveAttribute('data-call-watching', 'hidden');
  expect(errors).toEqual([]);
});

test('a room that is not a watcher’s is not watched from the watch route', async ({ page }) => {
  const participant: Watch = () => [200, { room: { ...WATCHER_ROOM().room, watcher: undefined }, closes_at: '2026-12-01T15:15:00Z' }];
  const { region, dock, errors } = await open(page, 'coordinator', participant);
  await region.getByRole('button', { name: 'Watch the call' }).click();
  await expect(region.locator('[data-call-watch-said]')).toHaveText('You may not watch this call right now.');
  await expect(dock.locator('[data-call-live]'), 'A PARTICIPANT’S ROOM FROM THE WATCH ROUTE IS JOINED (devices turned on)').toHaveCount(0);
  expect(errors).toEqual([]);
});

test('the people in the call are told while staff watch, and a watcher is in no list of people', async ({ page }) => {
  const { region, dock, asked, errors } = await open(page, 'tutor');
  await expect(region).toHaveAttribute('data-phase', 'ready');
  await expect(region.locator('[data-call-watch]'), 'A PARTICIPANT GETS THE WATCH BUTTON').toHaveCount(0);
  await region.getByRole('button', { name: 'Join the call' }).click();
  await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined');
  await page.evaluate(() => (window as any).__lk.join('pupil'));
  const panel = dock.getByRole('region', { name: 'Who is here' });
  await expect(panel.locator('[data-panel-person="pupil"]')).toBeVisible();
  await expect(dock.locator('[data-call-watched]')).toHaveCount(0);
  await page.evaluate(() => (window as any).__lk.join('coord', false, { role: 'watcher' }));
  await expect(dock.locator('[data-call-watched]'), 'A WATCHER IN THE CALL IS NOT SAID').toHaveText('Staff is watching this call.');
  await expect(panel.locator('[data-panel-person="coord"]'), 'A WATCHER IS LISTED AMONG THE PEOPLE').toHaveCount(0);
  await page.evaluate(() => (window as any).__lk.leave('coord'));
  await expect(dock.locator('[data-call-watched]'), 'THE WATCH IS STILL SAID AFTER THE WATCHER LEFT').toHaveCount(0);
  // another attribute is no watch
  await page.evaluate(() => (window as any).__lk.join('other', false, { role: 'pupil' }));
  await expect(panel.locator('[data-panel-person="other"]')).toBeVisible();
  await expect(dock.locator('[data-call-watched]')).toHaveCount(0);
  expect(asked.watch, 'A PARTICIPANT ASKS THE WATCH ROUTE').toBe(0);
  expect(errors).toEqual([]);
});

// review rev8 #155: the join route asked again when the person comes back to the call page answers as it does then;
// after a call, what the call was decides
for (const [status, body] of [[404, { code: 'record.not_found' }], [503, { code: 'server.unavailable' }]] as const)
  test(`a participant away from the page while the window closed still gets the report prompt (${status})`, async ({ page }) => {
    const { region, dock, asked, errors } = await open(page, 'tutor', undefined, (n) => (n === 1 ? [200, PARTICIPANT_ROOM] : [status, body]));
    await expect(region).toHaveAttribute('data-phase', 'ready');
    await region.getByRole('button', { name: 'Join the call' }).click();
    await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined');
    await page.evaluate(() => (window.location.hash = '#/page.home'));
    await expect(region).toHaveCount(0);
    await page.evaluate((h) => (window.location.hash = h), `#/${CALL_PAGE_ID}?id=o1&report=r1`);
    await expect.poll(() => asked.join, 'the join route is asked again on coming back').toBe(2);
    await expect(region.locator('[data-call-watch]'), 'A PARTICIPANT IS OFFERED WATCHING IN THEIR OWN CALL').toHaveCount(0);
    await dock.getByRole('button', { name: 'Leave the call' }).click();
    await expect(region.locator('[data-call-report]'), 'A PARTICIPANT LOSES THE REPORT PROMPT AFTER THE WINDOW CLOSED').toContainText('Write the report');
    await expect(region.locator('[data-call-watch]'), 'A PARTICIPANT IS TOLD THEY WERE WATCHING').toHaveCount(0);
    expect(errors).toEqual([]);
  });

test('a failure that is not a refusal keeps the device test and offers no watching', async ({ page }) => {
  const { region, errors } = await open(page, 'tutor', undefined, () => [503, { code: 'server.unavailable' }]);
  await expect(region).toHaveAttribute('data-phase', 'ready');
  await expect(region.getByText('The call is not available to you right now.')).toBeVisible();
  await expect(region.locator('.vc-check'), 'A FAILED JOIN ROUTE TAKES THE DEVICE TEST AWAY').toHaveCount(1);
  await expect(region.locator('[data-call-watch]'), 'A FAILED JOIN ROUTE IS TAKEN FOR A REFUSAL').toHaveCount(0);
  expect(errors).toEqual([]);
});
