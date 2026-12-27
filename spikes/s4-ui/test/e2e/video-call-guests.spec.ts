// An organiser's guest links on the call page (row k-call-guests part 3): the part is drawn only where the list
// answers (an organiser of the session, guests on); "Add a guest" shows the guest's address once, with Copy, the
// secret after `#` only; each link is listed with its end and joins, and revoking one is final. The routes are
// stand-ins answering as the server.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { meta } from './blueprints';
import { DEV, WEB } from './util';
import { signIn } from '../sign-in';
import { addCallPage, CALL_PAGE_ID } from '../video-call';
import { FAKE_LIVEKIT } from './fake-livekit';

const TENANT = 'oakridge-tutoring';
const AGENCY = '0190d6f4-1c2b-7a3e-9f00-1234567890ab';
const ID = (n: number) => `0190d6f4-1c2b-7a3e-9f00-0000000000a${n}`;
const SECRET = 'cd'.repeat(32);
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
test.use({
  timezoneId: 'UTC',
  permissions: ['clipboard-read', 'clipboard-write'],
  launchOptions: {
    ...(process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {}),
    args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'],
  },
});

const ROOM = {
  room: { service: 'livekit', url: 'ws://127.0.0.1:7880', token: 'tutor-1', reconnect: { attempts: 3 }, controls: [], backgrounds: [], hands: [], hands_version: 1 },
  closes_at: '2027-02-01T17:15:00Z',
};

type Item = { id: string; expires_at: string; revoked_at: string | null; joins: number };

type Opts = { organiser?: boolean; make?: (n: number) => [number, unknown]; join?: unknown; items?: Item[]; slowList?: number; failList?: number; base?: string };

/** The call page of session o1 as a tutor, the page's clock at 16:00 on the session's day. The list answers
 *  `organiser ? the links : not found` (read number `slowList` answers 2 s late, with the links as they were when it
 *  was asked; read number `failList` answers 500); with `asked.down` set, every guest-link request fails as a lost
 *  connection; making answers `make` (a link by default); revoking marks the link; the join answers `join` (the room by
 *  default). Each request is counted, with the revoke paths. */
async function open(page: Page, o: Opts = {}) {
  const organiser = o.organiser ?? true;
  const make = o.make ?? ((n: number): [number, unknown] => [200, { id: ID(n), tenant: AGENCY, link: `${ID(n)}.${SECRET}`, expires_at: '2027-02-01T17:15:00Z' }]);
  await page.clock.install({ time: new Date('2027-02-01T16:00:00Z') });
  const asked = { list: 0, make: 0, revoked: [] as string[], late: false, down: false };
  const items: Item[] = structuredClone(o.items ?? []);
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
    return json(route, 200, compileScreen(bundle, { roles: ['tutor'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id, link, act] = u.pathname.split('/').filter(Boolean);
    if (kind === 'occurrences' && entity === 'o1' && id === 'guest-links') {
      if (asked.down) return route.abort('internetdisconnected');
      if (!organiser) {
        if (route.request().method() === 'GET') asked.list++;
        else asked.make++;
        return json(route, 404, { code: 'record.not_found' });
      }
      if (link && act === 'revoke') {
        asked.revoked.push(link);
        const i = items.find((x) => x.id === link);
        if (i) i.revoked_at = '2027-02-01T16:10:00Z';
        return json(route, 200, { revoked: true });
      }
      if (route.request().method() === 'POST') {
        const [status, body] = make(++asked.make);
        if (status === 200) items.unshift({ id: (body as any).id, expires_at: (body as any).expires_at, revoked_at: null, joins: 0 });
        return json(route, status, body);
      }
      const n = ++asked.list;
      if (n === o.failList) return json(route, 500, { code: 'internal' });
      const now = structuredClone(items);
      if (n === o.slowList) return new Promise<void>((done) => setTimeout(() => void json(route, 200, { items: now }).then(() => ((asked.late = true), done())), 2000));
      return json(route, 200, { items: now });
    }
    if (kind === 'occurrences' && id === 'join') return json(route, 200, o.join ?? ROOM);
    if (kind === 'occurrences') return json(route, 404, { code: 'record.not_found' });
    if (kind === 'meta') return json(route, 200, meta(entity));
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  const errs: string[] = [];
  page.on('pageerror', (e) => errs.push(e.message));
  await signIn(page, 't');
  await page.goto(`${o.base ?? WEB}/?tenant=${TENANT}&roles=tutor&client=web-1&locale=en#/${CALL_PAGE_ID}?id=o1&report=r1`);
  const region = page.getByRole('region', { name: 'Video call' });
  return { region, guests: region.getByRole('region', { name: 'Guests' }), asked, errors: errs };
}

test('an organiser invites a guest: the address once, with Copy; the link listed with its end; revoked for good', async ({ page }) => {
  const { region, guests, asked, errors } = await open(page);
  await expect(guests, 'THE ORGANISER GETS NO GUEST LINKS').toBeVisible();
  await expect(guests).toContainText('camera and microphone only');
  await expect(region.getByRole('button', { name: 'Join the call' })).toBeVisible();
  await guests.getByRole('button', { name: 'Add a guest' }).click();
  const address = guests.getByLabel('The guest’s address, shown only now');
  await expect(address, 'THE GUEST ADDRESS IS NOT SHOWN').toHaveValue(new RegExp(`\\?guest=${TENANT}#${AGENCY}\\.${ID(1)}\\.${SECRET}$`));
  const shown = await address.inputValue();
  expect(new URL(shown).search, 'THE GUEST ADDRESS CARRIES THE PAGE’S QUERY').toBe(`?guest=${TENANT}`);
  await guests.getByRole('button', { name: 'Copy' }).click();
  await expect(guests.locator('[data-call-guest-made] [role="status"]')).toHaveText('Copied. It works until 05:15 PM.');
  expect(await page.evaluate(() => navigator.clipboard.readText()), 'THE COPIED ADDRESS IS NOT THE SHOWN ONE').toBe(shown);
  const open1 = guests.locator('[data-usable="yes"]');
  await expect(open1, 'THE MADE LINK NOT LISTED').toHaveCount(1);
  await expect(open1).toContainText('It works until 05:15 PM. · Joined: 0');
  expect(asked.make).toBe(1);
  // a second link: both listed, the new one first and shown; revoking the first keeps the second shown
  await guests.getByRole('button', { name: 'Add a guest' }).click();
  await expect(address).toHaveValue(new RegExp(`${ID(2)}\\.${SECRET}$`));
  await expect(guests.locator('[data-usable="yes"]')).toHaveCount(2);
  await guests.locator('[data-usable="yes"]').nth(1).getByRole('button', { name: 'Revoke' }).click();
  await expect(guests.locator('[data-usable="no"]'), 'A REVOKED LINK STILL OPEN').toHaveCount(1);
  await expect(guests.locator('[data-usable="no"]')).toContainText('Revoked · Joined: 0');
  await expect(guests.locator('[data-usable="no"]').getByRole('button', { name: 'Revoke' }), 'A REVOKED LINK CAN BE REVOKED AGAIN').toHaveCount(0);
  expect(asked.revoked, 'THE WRONG LINK REVOKED').toEqual([ID(1)]);
  await expect(address, 'ANOTHER LINK’S REVOKE HID THE ADDRESS JUST MADE').toHaveValue(new RegExp(`${ID(2)}\\.${SECRET}$`));
  await guests.locator('[data-usable="yes"]').getByRole('button', { name: 'Revoke' }).click();
  await expect(address, 'A REVOKED LINK’S ADDRESS STILL SHOWN').toHaveCount(0);
  expect(asked.revoked).toEqual([ID(1), ID(2)]);
  expect(errors).toEqual([]);
});

test('an address just made stays on the page when the organiser joins the call', async ({ page }) => {
  const { region, guests, errors } = await open(page);
  await guests.getByRole('button', { name: 'Add a guest' }).click();
  const address = guests.getByLabel('The guest’s address, shown only now');
  await expect(address).toHaveValue(new RegExp(`${ID(1)}\\.${SECRET}$`));
  await region.getByRole('button', { name: 'Join the call' }).click();
  await expect(region).toHaveAttribute('data-phase', 'in_call');
  await expect(address, 'JOINING THE CALL LOSES THE ADDRESS JUST MADE').toHaveValue(new RegExp(`${ID(1)}\\.${SECRET}$`));
  expect(errors).toEqual([]);
});

test('before the window opens an organiser hands links out; an ended link cannot be revoked', async ({ page }) => {
  const ended: Item = { id: ID(9), expires_at: '2027-02-01T15:30:00Z', revoked_at: null, joins: 1 };
  const { region, guests, errors } = await open(page, { join: { opens_at: '2027-02-01T16:50:00Z' }, items: [ended] });
  await expect(region.getByRole('button', { name: 'Join the call' })).toHaveCount(0);
  await expect(guests, 'NO GUEST LINKS BEFORE THE WINDOW OPENS').toBeVisible();
  const over = guests.locator(`[data-guest-link="${ID(9)}"]`);
  await expect(over, 'AN ENDED LINK SHOWN AS OPEN').toHaveAttribute('data-usable', 'no');
  await expect(over).toContainText('Over · Joined: 1');
  await expect(over.getByRole('button', { name: 'Revoke' }), 'AN ENDED LINK CAN BE REVOKED').toHaveCount(0);
  await guests.getByRole('button', { name: 'Add a guest' }).click();
  await expect(guests.getByLabel('The guest’s address, shown only now')).toHaveValue(new RegExp(`${ID(1)}\\.${SECRET}$`));
  expect(errors).toEqual([]);
});

test('an older list answer arriving late never shows a revoked link open again', async ({ page }) => {
  // read 3 (after the second link) answers late, with the first link still open; the revoke's read answers at once
  const { guests, asked, errors } = await open(page, { slowList: 3 });
  const add = guests.getByRole('button', { name: 'Add a guest' });
  await add.click();
  await expect(guests.locator(`[data-guest-link="${ID(1)}"]`)).toHaveAttribute('data-usable', 'yes');
  await add.click();
  await expect(add).toBeEnabled();
  await guests.locator(`[data-guest-link="${ID(1)}"]`).getByRole('button', { name: 'Revoke' }).click();
  await expect(guests.locator(`[data-guest-link="${ID(1)}"]`)).toHaveAttribute('data-usable', 'no');
  expect(asked.late, 'the late answer came before the revoke: the test proves nothing').toBe(false);
  await expect.poll(() => asked.late, { timeout: 5000 }).toBe(true);
  await page.waitForTimeout(300);
  await expect(guests.locator(`[data-guest-link="${ID(1)}"]`), 'A LATE OLDER LIST SHOWS A REVOKED LINK OPEN AGAIN').toHaveAttribute('data-usable', 'no');
  expect(errors).toEqual([]);
});

test('anyone the list refuses gets no guest part and makes nothing', async ({ page }) => {
  const { region, guests, asked, errors } = await open(page, { organiser: false });
  await expect(region.getByRole('button', { name: 'Join the call' })).toBeVisible();
  await page.waitForTimeout(300);
  expect(asked.list, 'the list is asked once, on opening').toBe(1);
  expect(asked.make, 'A LINK MADE FOR SOMEONE THE LIST REFUSES').toBe(0);
  await expect(guests, 'A PERSON THE LIST REFUSES GETS GUEST LINKS').toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a link the server refuses to make, or an answer that is no link, says so and shows no address', async ({ page }) => {
  const make = (n: number): [number, unknown] => (n === 1 ? [404, { code: 'record.not_found' }] : [200, { id: ID(n), tenant: 'oakridge', link: 'x', expires_at: '2027-02-01T17:15:00Z' }]);
  const { guests, errors } = await open(page, { make });
  await guests.getByRole('button', { name: 'Add a guest' }).click();
  await expect(guests.getByRole('alert'), 'A REFUSED INVITE NOT SAID').toHaveText('That did not work. Try again.');
  await guests.getByRole('button', { name: 'Add a guest' }).click();
  await expect(guests.getByRole('alert')).toHaveText('That did not work. Try again.');
  await expect(guests.getByLabel('The guest’s address, shown only now'), 'AN ANSWER THAT IS NO LINK SHOWN AS AN ADDRESS').toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a failed change says so and keeps the links: the connection lost while revoking', async ({ page }) => {
  const { guests, asked, errors } = await open(page);
  await guests.getByRole('button', { name: 'Add a guest' }).click();
  const link = guests.locator(`[data-guest-link="${ID(1)}"]`);
  await expect(link).toHaveAttribute('data-usable', 'yes');
  asked.down = true;
  await link.getByRole('button', { name: 'Revoke' }).click();
  await expect(guests.getByRole('alert'), 'A FAILED REVOKE IS NOT SAID').toHaveText('That did not work. Try again.');
  await expect(link, 'A FAILED REVOKE HIDES THE LINKS').toHaveAttribute('data-usable', 'yes');
  expect(asked.revoked).toEqual([]);
  expect(errors).toEqual([]);
});

test('a list read that fails after a guest is added keeps the address just made', async ({ page }) => {
  // read 1 opens the page; read 2, after the make, answers 500
  const { guests, errors } = await open(page, { failList: 2 });
  await guests.getByRole('button', { name: 'Add a guest' }).click();
  const address = guests.getByLabel('The guest’s address, shown only now');
  await expect(address).toHaveValue(new RegExp(`${ID(1)}\\.${SECRET}$`));
  await page.waitForTimeout(300);
  await expect(address, 'A FAILED READ LOSES THE ADDRESS JUST MADE').toHaveValue(new RegExp(`${ID(1)}\\.${SECRET}$`));
  await expect(guests).toBeVisible();
  expect(errors).toEqual([]);
});

test('the part is drawn in a development build too (React mounts twice there)', async ({ page }) => {
  const { guests } = await open(page, { base: DEV });
  await expect(guests, 'NO GUEST LINKS IN A DEVELOPMENT BUILD').toBeVisible({ timeout: 20000 });
});
