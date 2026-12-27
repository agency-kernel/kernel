// The guest's join page (row k-call-guests part 4): the address an organiser handed out opens a page outside the
// signed-in app. It loads none of the app (no sign-in settings, no clients file, no screen document, no rows), asks
// only `POST /v1/guest-join` with the agency and the link in the body, and keeps the link nowhere: no URL of any
// request, no storage, no console line carries it. Every refusal shows the one same line; before the window, the time
// the call starts; a server failure, a line and a way to try again. The call is a guest's: no chat, board, hands,
// background or screen share. The join route is a stand-in answering as the server; the LiveKit client is the
// stand-in served in place of its chunk (`fake-livekit.ts`).
import { test, expect, type Page, type Route } from '@playwright/test';
import { DEV, WEB } from './util';
import { FAKE_LIVEKIT } from './fake-livekit';

const NAME = 'oakridge-tutoring';
const AGENCY = '0190d6f4-1c2b-7a3e-9f00-1234567890ab';
const ID = '0190d6f4-1c2b-7a3e-9f00-0000000000a1';
const SECRET = 'cd'.repeat(32);
const REFUSED = 'This link does not let you join a call. Ask the person who sent it for a new one.';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
test.use({
  timezoneId: 'UTC',
  locale: 'en-GB',
  launchOptions: {
    ...(process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {}),
    args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'],
  },
});

const ROOM = {
  room: {
    service: 'livekit', url: 'ws://127.0.0.1:7880', token: 'guest-1', guest: true, expires_at: '2027-02-01T17:15:00Z', reconnect: { attempts: 3 },
    // what a guest's answer never carries, and the page would refuse to give anyway
    controls: ['hand', 'background', 'devices', 'people'], screen_share: true, rating: true,
  },
  until: '2027-02-01T17:15:00Z',
};

/** Opens the guest's address (`hash`: the fragment, the link by default); the join answers `answers` in turn (the last
 *  one again after). Every request the page makes is kept, with the join's bodies, the console and the storage. */
type More = { base?: string; at?: string; logo?: string };
async function open(page: Page, answers: [number, unknown][] = [[200, ROOM]], hash = `#${AGENCY}.${ID}.${SECRET}`, mark = `guest=${NAME}`, more: More = {}) {
  // the session's day, inside the window by default: the token is renewed only a minute before its end (17:15)
  await page.clock.install({ time: new Date(more.at ?? '2027-02-01T16:00:00Z') });
  // the agency's logo, when the test gives it one (the fixture agency has none)
  if (more.logo)
    await page.route(`**/theme/${NAME}/brand.json`, (r) => json(r, 200, { light: { logo: { full: more.logo }, fonts: [] }, dark: { logo: { full: more.logo }, fonts: [] } }));
  const requests: string[] = [];
  const joins: unknown[] = [];
  const consoleLines: string[] = [];
  const cookies: string[] = [];
  // the app's own sign-in cookie on this origin: the guest's join must not carry it
  await page.context().addCookies([{ name: 'signed_in', value: 'staff', url: more.base ?? WEB }]);
  page.on('request', (r) => requests.push(`${r.method()} ${r.url()}`));
  page.on('console', (m) => consoleLines.push(m.text()));
  page.on('pageerror', (e) => consoleLines.push(String(e)));
  await page.route('**/assets/livekit-client*.js*', (route) =>
    new URL(route.request().url()).search === '?real' ? route.fallback() : route.fulfill({ status: 200, contentType: 'text/javascript', body: FAKE_LIVEKIT }),
  );
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    if (u.pathname !== '/v1/guest-join' || route.request().method() !== 'POST') return json(route, 418, { asked: u.pathname });
    joins.push(route.request().postDataJSON());
    cookies.push(route.request().headers()['cookie'] ?? '');
    const [status, body] = answers[Math.min(joins.length, answers.length) - 1];
    return json(route, status, body);
  });
  await page.goto(`${more.base ?? WEB}/?${mark}${hash}`);
  const region = page.getByRole('region', { name: 'Video call' });
  /** What the page kept or sent: no request URL, storage or console line may carry the secret. */
  const leaks = async () => {
    const stored = await page.evaluate(() => JSON.stringify({ l: { ...localStorage }, s: { ...sessionStorage } }));
    return [...requests, stored, ...consoleLines].filter((x) => x.includes(SECRET));
  };
  return { region, requests, joins, cookies, leaks };
}

test('a guest joins by the link alone: the look and words of the agency, the device check, the call as a guest', async ({ page }) => {
  const { region, requests, joins, leaks } = await open(page);
  // first: nothing of the signed-in app is fetched once the page has settled
  await page.waitForLoadState('networkidle');
  const appFiles = () => requests.filter((r) => /\/(clients\.json|signin\.json|docs\/|data\/)/.test(new URL(r.split(' ')[1]).pathname));
  expect(appFiles(), 'THE GUEST PAGE LOADS THE SIGNED-IN APP').toEqual([]);
  await expect(page.locator('[data-state="guest"]')).toBeVisible();
  await expect(region).toContainText('You join as a guest: your camera and microphone only.');
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  await region.getByRole('button', { name: 'Join the call' }).click();
  await expect(region.locator('[data-call-live="joined"]')).toBeVisible();
  // a guest's call: camera and microphone, nothing more
  await expect(region.getByRole('button', { name: 'Leave' })).toBeVisible();
  await expect(region.getByRole('button', { name: 'Raise hand' }), 'A GUEST CAN RAISE A HAND').toHaveCount(0);
  await expect(region.getByRole('combobox', { name: 'Background' }), 'A GUEST CHOOSES A BACKGROUND').toHaveCount(0);
  await expect(region.getByRole('button', { name: 'Share screen' }), 'A GUEST SHARES A SCREEN').toHaveCount(0);
  await expect(region.getByRole('region', { name: 'Chat' }), 'A GUEST HAS THE CHAT').toHaveCount(0);
  await expect(region.getByRole('region', { name: 'Who is here' })).toHaveCount(0);
  await expect(region.getByRole('region', { name: 'Whiteboard' }), 'A GUEST HAS THE BOARD').toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__lk.calls.filter((c: unknown[]) => c[0] === 'connect').map((c: unknown[]) => c[2]))).toEqual(['guest-1']);
  await region.getByRole('button', { name: 'Leave' }).click();
  await expect(region).toContainText('You have left the call.');
  await region.getByRole('button', { name: 'Join again' }).click();
  await expect(region.locator('[data-call-live="joined"]')).toBeVisible();
  // the join, with the agency and the link in its body, is the only route the page asked
  expect(joins).toEqual([
    { tenant: AGENCY, link: `${ID}.${SECRET}` },
    { tenant: AGENCY, link: `${ID}.${SECRET}` },
  ]);
  const asked = requests.filter((r) => new URL(r.split(' ')[1]).pathname.startsWith('/v1/'));
  expect(new Set(asked.map((r) => `${r.split(' ')[0]} ${new URL(r.split(' ')[1]).pathname}`)), 'THE GUEST PAGE ASKS ANOTHER ROUTE THAN THE JOIN').toEqual(new Set(['POST /v1/guest-join']));
  expect(appFiles(), 'THE GUEST PAGE LOADS THE SIGNED-IN APP').toEqual([]);
  expect(requests.filter((r) => new URL(r.split(' ')[1]).pathname.includes(`theme/${NAME}/`)).length, 'the agency’s look and words are read').toBeGreaterThan(0);
  expect(await leaks(), 'THE LINK IS KEPT OR SENT OUTSIDE THE JOIN’S BODY').toEqual([]);
});

test('every refusal is the one same line, an address that is not a link asking nothing', async ({ page, context }) => {
  for (const [status, body] of [
    [404, { code: 'record.not_found' }],
    [429, { code: 'rate.limited', retry_after: 30 }],
    [200, { room: { ...ROOM.room, guest: false }, until: ROOM.until }],
  ] as [number, unknown][]) {
    const p = await context.newPage();
    const { region, joins } = await open(p, [[status, body]]);
    await expect(region.locator('[data-guest-refused]'), `${status}`).toHaveText(REFUSED);
    await expect(region.getByRole('button'), 'A REFUSED GUEST GETS SOMETHING TO DO').toHaveCount(0);
    expect(joins.length).toBe(1);
    await p.close();
  }
  const { region, joins } = await open(page, [[200, ROOM]], `#${AGENCY}.${ID}.nope`);
  await expect(region.locator('[data-guest-refused]'), 'A BROKEN LINK IS NOT THE SAME LINE').toHaveText(REFUSED);
  expect(joins, 'A FRAGMENT THAT IS NOT A LINK IS SENT').toEqual([]);
});

test('before the window the page says when the call starts; a failure says so; each may be asked again', async ({ page }) => {
  const { region, joins } = await open(page, [
    [200, { opens_at: '2027-02-01T16:50:00Z' }],
    [503, { code: 'unavailable' }],
    [200, ROOM],
  ]);
  await expect(region.locator('[data-guest-from]')).toHaveText('You can join from 16:50. Come back then.');
  await expect(region.getByRole('button', { name: 'Join the call' })).toHaveCount(0);
  await region.getByRole('button', { name: 'Try again' }).click();
  await expect(region.getByRole('alert')).toHaveText('That did not work. Try again.');
  await expect(region.locator('[data-guest-refused]'), 'A FAILURE SAID AS A REFUSAL').toHaveCount(0);
  await region.getByRole('button', { name: 'Try again' }).click();
  await expect(region.getByRole('button', { name: 'Join the call' })).toBeVisible();
  expect(joins.length).toBe(3);
});

test.describe('in the agency’s other language', () => {
  test.use({ locale: 'fr-FR' });
  test('a French browser gets the French page', async ({ page }) => {
    await open(page, [[404, { code: 'record.not_found' }]]);
    const region = page.locator('[data-guest]');
    await expect(page.locator('html'), 'THE GUEST PAGE IS NOT IN THE AGENCY’S LANGUAGE').toHaveAttribute('lang', 'fr');
    await expect(region.getByRole('heading', { level: 1 })).toHaveText('Appel vidéo');
    await expect(region.locator('[data-guest-refused]'), 'THE AGENCY’S WORDS ARE NOT READ').toHaveText("Ce lien ne permet pas de rejoindre un appel. Demandez-en un nouveau à la personne qui vous l'a envoyé.");
    await expect(region).toContainText('Vous rejoignez en invité');
  });
});

test('the page has the agency’s look: its theme’s colours and its logo', async ({ page }) => {
  await open(page, [[404, { code: 'record.not_found' }]], undefined, undefined, { logo: 'brand/oakridge-tutoring/logo.svg' });
  const app = page.locator('[data-state="guest"]');
  // the fixture agency's primary colour (its theme), not the shell's own
  await expect.poll(() => app.evaluate((e) => getComputedStyle(e).getPropertyValue('--color-brand-primary').trim()), { message: 'THE GUEST PAGE HAS NOT THE AGENCY’S LOOK' }).toBe('#b4441f');
  await expect(page.locator('img.signed-out-logo'), 'THE GUEST PAGE HAS NOT THE AGENCY’S LOGO').toHaveAttribute('src', 'brand/oakridge-tutoring/logo.svg');
});

test('a link opened the day before says the day it may be used from', async ({ page }) => {
  const { region } = await open(page, [[200, { opens_at: '2027-02-02T16:50:00Z' }]], undefined, undefined, { at: '2027-02-01T17:00:00Z' });
  const from = region.locator('[data-guest-from]');
  await expect(from, 'A TIME OF ANOTHER DAY GIVEN WITHOUT ITS DAY').toContainText('2 February');
  await expect(from).toContainText('16:50');
});

test('the token is renewed before its end with the same link; a renewal refused keeps the call', async ({ page }) => {
  // the renewal is answered with a refusal (the link revoked meanwhile): the call under way stays
  const { region, joins, cookies } = await open(page, [[200, ROOM], [404, { code: 'record.not_found' }]]);
  await region.getByRole('button', { name: 'Join the call' }).click();
  await expect(region.locator('[data-call-live="joined"]')).toBeVisible();
  // a minute before 17:15, the line asks the join again
  await page.clock.runFor(74 * 60 * 1000 + 30 * 1000);
  await expect.poll(() => joins.length, { message: 'THE TOKEN IS NOT RENEWED' }).toBe(2);
  expect(joins[1]).toEqual({ tenant: AGENCY, link: `${ID}.${SECRET}` });
  await expect(region.locator('[data-call-live="joined"]'), 'A REFUSED RENEWAL TAKES THE CALL OFF').toBeVisible();
  await expect(region.locator('[data-guest-refused]'), 'A REFUSED RENEWAL TAKES THE CALL OFF').toHaveCount(0);
  expect(cookies, 'THE GUEST’S JOIN CARRIES THE APP’S COOKIE').toEqual(['', '']);
});

test('another link pasted in the same tab is read: a refused link, then the new one joins', async ({ page }) => {
  const NEW = 'b'.repeat(64);
  const { region, joins } = await open(page, [[404, { code: 'record.not_found' }], [200, ROOM]]);
  await expect(region.locator('[data-guest-refused]')).toBeVisible();
  await page.evaluate((h) => (window.location.hash = h), `#${AGENCY}.${ID}.${NEW}`);
  await expect(page.getByRole('region', { name: 'Video call' }).getByRole('button', { name: 'Join the call' }), 'A NEW LINK IN THE SAME TAB IS NOT READ').toBeVisible();
  expect(joins.at(-1)).toEqual({ tenant: AGENCY, link: `${ID}.${NEW}` });
});

test('in a development build (React mounts twice) the page joins too, asking once', async ({ page }) => {
  const { region, joins } = await open(page, [[200, ROOM]], undefined, undefined, { base: DEV });
  await expect(region.getByRole('button', { name: 'Join the call' }), 'THE GUEST PAGE NEVER READY IN A DEVELOPMENT BUILD').toBeVisible({ timeout: 20000 });
  expect(joins.length, 'THE GUEST PAGE ASKS THE JOIN TWICE AT OPENING').toBe(1);
});
