// Rating a call (row k-call-rating): after hanging up, a person whose join answer says so (`room.rating`) is asked how
// the call went, five stars or "Not now", sent once and then thanked; nobody else is asked, a watcher never, and
// nothing is sent during the call. The LiveKit client is the stand-in served in place of its chunk
// (`fake-livekit.ts`); the routes are stand-ins answering as the server.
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

const RATED_ROOM = {
  room: { service: 'livekit', url: 'ws://127.0.0.1:7880', token: 'tutor-1', screen_share: true, reconnect: { attempts: 3 }, controls: ['people', 'raise_hand'], backgrounds: [], hands: [], hands_version: 1, rating: true },
  closes_at: '2026-12-01T15:15:00Z',
};

/** The call page of session o1 as `role`. The join route gives the coordinator nothing (not in the call: not found)
 * and the tutor what `join` says (a room that asks to rate, by default); the rating route answers as `rate` says, and
 * each body sent to it is kept; the watch route answers as `watch` says. */
async function open(page: Page, role: 'coordinator' | 'tutor', join: Watch = () => [200, RATED_ROOM], rate: Watch = () => [201, {}], watch: Watch = () => [200, WATCHER_ROOM()]) {
  const asked = { watch: 0, join: 0, board: 0, hand: 0 };
  const sent: unknown[] = [];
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
    if (kind === 'occurrences' && entity === 'o1' && id === 'rating') {
      sent.push(route.request().postDataJSON());
      const [status, body] = rate(sent.length);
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
  return { region: page.getByRole('region', { name: 'Video call' }), dock: page.locator('[data-call-dock]'), asked, sent, errors: errs };
}


/** Joins the call as the tutor and leaves it; returns the call page's parts. */
async function callAndLeave(page: Page, join?: Watch, rate?: Watch) {
  const o = await open(page, 'tutor', join, rate);
  await expect(o.region).toHaveAttribute('data-phase', 'ready');
  await o.region.getByRole('button', { name: 'Join the call' }).click();
  await expect(o.dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined');
  await page.waitForTimeout(300);
  expect(o.sent, 'A RATING SENT DURING THE CALL').toEqual([]);
  await expect(o.region.locator('[data-call-rating]'), 'THE RATING ASKED DURING THE CALL').toHaveCount(0);
  await o.dock.getByRole('button', { name: 'Leave the call' }).click();
  await expect(o.region.locator('[data-call-report]')).toContainText('The call is over.');
  return o;
}

test('after hanging up, the person the join answer names rates the call once, then is thanked', async ({ page }) => {
  const { region, sent, errors } = await callAndLeave(page);
  const ask = region.getByRole('group', { name: 'How was the call?' });
  await expect(ask, 'THE PERSON TO ASK IS NOT ASKED').toBeVisible();
  await expect(ask.locator('[data-stars]')).toHaveCount(5);
  await ask.getByRole('button', { name: '4 of 5: good' }).click();
  await expect(region.locator('[data-call-rated]')).toHaveText('Thank you.');
  await expect(region.locator('[data-call-rating]'), 'ASKED AGAIN AFTER ANSWERING').toHaveCount(0);
  expect(sent, 'THE STARS CHOSEN ARE NOT THE ONES SENT').toEqual([{ stars: 4 }]);
  // the report prompt stays beside it
  await expect(region.locator('[data-call-report]')).toContainText('Write the report');
  // a second call on the same page, left again: not asked again
  await region.getByRole('button', { name: 'Join again' }).click();
  await page.locator('[data-call-dock]').getByRole('button', { name: 'Leave the call' }).click();
  await expect(region.locator('[data-call-report]')).toContainText('The call is over.');
  await expect(region.locator('[data-call-rating]'), 'ASKED AGAIN ON THE NEXT CALL').toHaveCount(0);
  expect(sent).toHaveLength(1);
  expect(errors).toEqual([]);
});

test('"Not now" is an answer too: sent once, with no stars', async ({ page }) => {
  const { region, sent, errors } = await callAndLeave(page);
  await region.getByRole('group', { name: 'How was the call?' }).getByRole('button', { name: 'Not now' }).click();
  await expect(region.locator('[data-call-rated]')).toHaveText('Thank you.');
  expect(sent, 'NOT NOW NOT SENT AS AN ANSWER').toEqual([{ stars: null }]);
  expect(errors).toEqual([]);
});

test('nobody the join answer does not name is asked', async ({ page }) => {
  const plain: Watch = () => [200, { ...RATED_ROOM, room: { ...RATED_ROOM.room, rating: undefined } }];
  const { region, sent, errors } = await callAndLeave(page, plain);
  await page.waitForTimeout(300);
  await expect(region.locator('[data-call-rating]'), 'ASKED WITHOUT THE JOIN ANSWER SAYING SO').toHaveCount(0);
  expect(sent).toEqual([]);
  expect(errors).toEqual([]);
});

test('a failed answer says so and may be sent again; one already given is thanked', async ({ page }) => {
  const { region, sent, errors } = await callAndLeave(page, undefined, (n) => (n === 1 ? [503, { code: 'server.unavailable' }] : [409, { code: 'call.already_rated' }]));
  const ask = region.getByRole('group', { name: 'How was the call?' });
  await ask.getByRole('button', { name: '2 of 5: bad' }).click();
  await expect(ask.getByRole('alert'), 'A FAILED RATING IS NOT SAID').toHaveText('Your answer could not be sent. Try again.');
  await expect(ask.getByRole('button', { name: '5 of 5: very good' })).toBeEnabled();
  await ask.getByRole('button', { name: '5 of 5: very good' }).click();
  await expect(region.locator('[data-call-rated]'), 'AN ANSWER ALREADY GIVEN IS ASKED AGAIN').toHaveText('Thank you.');
  expect(sent).toEqual([{ stars: 2 }, { stars: 5 }]);
  expect(errors).toEqual([]);
});

test('a refusal that will never pass closes the question and says so (review rev7 #196)', async ({ page }) => {
  const { region, sent, errors } = await callAndLeave(page, undefined, () => [404, { code: 'record.not_found' }]);
  await region.getByRole('group', { name: 'How was the call?' }).getByRole('button', { name: '4 of 5: good' }).click();
  await expect(region.locator('[data-call-rated]'), 'A REFUSAL FOR GOOD KEEPS THE QUESTION OPEN').toHaveText('This call can no longer be rated.');
  await expect(region.locator('[data-call-rating]')).toHaveCount(0);
  expect(sent).toEqual([{ stars: 4 }]);
  expect(errors).toEqual([]);
});

test('"Not now" closes the question even when it cannot be sent', async ({ page }) => {
  const { region, sent, errors } = await callAndLeave(page, undefined, () => [503, { code: 'server.unavailable' }]);
  await region.getByRole('group', { name: 'How was the call?' }).getByRole('button', { name: 'Not now' }).click();
  await expect(region.locator('[data-call-rating]'), 'A FAILED NOT NOW KEEPS THE QUESTION OPEN').toHaveCount(0);
  await expect(region.locator('[data-call-rated]')).toHaveCount(0);
  await expect(region.locator('[data-call-report]')).toContainText('Write the report');
  expect(sent).toEqual([{ stars: null }]);
  expect(errors).toEqual([]);
});

test('a watcher is never asked, whatever the room says', async ({ page }) => {
  const rated: Watch = () => [200, { ...WATCHER_ROOM(), room: { ...WATCHER_ROOM().room, rating: true } }];
  const { region, dock, sent, errors } = await open(page, 'coordinator', undefined, undefined, rated);
  await region.getByRole('button', { name: 'Watch the call' }).click();
  await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined');
  await dock.getByRole('button', { name: 'Stop watching' }).click();
  await expect(region.locator('[data-call-watch]')).toContainText('You stopped watching.');
  await expect(region.locator('[data-call-rating]'), 'A WATCHER IS ASKED TO RATE').toHaveCount(0);
  expect(sent).toEqual([]);
  expect(errors).toEqual([]);
});
