// The call's own controls (row k-call-controls) in a joined call: the LiveKit client is a stand-in served in place of
// its chunk (`fake-livekit.ts`: a room that joins at once, other people brought in by the test), while the camera and
// microphone are the browser's own fake devices (Chromium's), so changing them and asking the microphone again are
// real. The join answer names the controls; the hand route is a stand-in keeping the hands as the server does.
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
  launchOptions: {
    ...(process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {}),
    args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'],
  },
});

const ALL = ['raise_hand', 'people', 'noise_reduction', 'devices', 'background', 'mic_boost'];

/** The call page of session o1 as `who`, joined: the join answer gives `controls` and the hands raised; the hand
 * route keeps the hands (own hand only; the animator lowers another's) and records each post. */
async function joined(
  page: Page,
  who: string,
  opts: { animator?: boolean; controls?: string[]; hands?: string[]; holdAnswerMs?: number; contended?: number; backgrounds?: string[]; policy?: string } = {},
) {
  // `version` is the board record's, raised by each write; `contended`: so many first posts are refused as the
  // server refuses a write that lost to others every time
  const state = { hands: [...(opts.hands ?? [])], version: 5, posted: [] as unknown[], contended: opts.contended ?? 0, reports: [] as Record<string, unknown>[] };
  const files: any = addCallPage(structuredClone(loadTenant(TENANT)));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  // the stand-in for the chunk; the stand-in loads the real chunk (`?real`) for LiveKit's own track classes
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
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'occurrences' && id === 'join')
      return json(route, 200, {
        room: { service: 'livekit', url: 'ws://127.0.0.1:7880', token: `${who}-1`, screen_share: !!opts.animator, reconnect: { attempts: 3 }, controls: opts.controls ?? ALL, backgrounds: opts.backgrounds ?? [], hands: state.hands, hands_version: state.version },
        closes_at: '2026-12-01T15:15:00Z',
      });
    if (kind === 'occurrences' && entity === 'o1' && id === 'hand') {
      const b = route.request().postDataJSON() ?? {};
      state.posted.push(b);
      if (state.contended > 0) {
        state.contended--;
        return json(route, 409, { code: 'write.contended', params: {}, status: 409 });
      }
      const whose = b.party_id ?? who;
      if (whose !== who && (b.up || !opts.animator)) return json(route, 403, { code: 'call.control_off', params: {}, status: 403 });
      state.hands = state.hands.filter((h) => h !== whose).concat(b.up ? [whose] : []);
      const answer = { hands: state.hands, version: ++state.version };
      if (!opts.holdAnswerMs) return json(route, 200, answer);
      return new Promise<void>((done) => setTimeout(() => void json(route, 200, answer).then(done), opts.holdAnswerMs));
    }
    if (kind === 'occurrences' && id === 'board') return json(route, 404, { code: 'record.not_found' });
    if (kind === 'diagnostics') return (state.reports.push(route.request().postDataJSON()), json(route, 200, { kept: true }));
    if (kind === 'meta') return json(route, 200, meta(entity));
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  // the page under the server's policy (crates/server/src/ui.rs), when the test gives one
  if (opts.policy)
    await page.route(
      (u) => u.origin === new URL(WEB).origin && u.pathname === '/',
      async (route) => {
        if (route.request().resourceType() !== 'document') return route.fallback();
        const res = await route.fetch();
        await route.fulfill({ response: res, headers: { ...res.headers(), 'content-security-policy': opts.policy! } });
      },
    );
  const errs: string[] = [];
  page.on('pageerror', (e) => errs.push(e.message));
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=tutor&client=web-1&locale=en#/${CALL_PAGE_ID}?id=o1&report=r1`);
  const r = page.getByRole('region', { name: 'Video call' });
  await expect(r).toHaveAttribute('data-phase', 'ready');
  await r.getByRole('button', { name: 'Join the call' }).click();
  const dock = page.locator('[data-call-dock]');
  await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined');
  return { dock, state, errors: errs };
}

const calls = (page: Page) => page.evaluate(() => (window as any).__lk.calls as unknown[][]);

test('a person gets the controls the join answer names, and only those', async ({ page }) => {
  const { dock, errors } = await joined(page, 'pupil', { controls: ['raise_hand'] });
  await expect(dock.getByRole('button', { name: 'Raise hand' })).toBeVisible();
  for (const name of ['Camera', 'Microphone']) await expect(dock.getByRole('combobox', { name, exact: true }), `A ${name.toUpperCase()} CHOICE NOT GIVEN IS SHOWN`).toHaveCount(0);
  await expect(dock.getByLabel('Reduce background noise'), 'A CONTROL NOT GIVEN IS SHOWN').toHaveCount(0);
  await expect(dock.getByLabel('Make my microphone louder')).toHaveCount(0);
  await expect(dock.getByRole('region', { name: 'Who is here' })).toHaveCount(0);
  await expect(dock.getByRole('combobox', { name: 'Background' }), 'A BACKGROUND CHOICE NOT GIVEN IS SHOWN').toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a raised hand goes to the server and shows to all; the animator lowers a pupil’s hand; muted microphones show', async ({ page }) => {
  const { dock, state, errors } = await joined(page, 'tutor', { animator: true, hands: ['pupil'] });
  // a pupil already in the call has a raised hand: the join answer said so
  await page.evaluate(() => (window as any).__lk.join('pupil'));
  const panel = dock.getByRole('region', { name: 'Who is here' });
  await expect(panel.locator('[data-panel-person="pupil"]'), 'A LATE ARRIVAL DOES NOT SEE THE RAISED HAND').toContainText('Person 1 · hand raised');
  await dock.getByRole('button', { name: 'Raise hand' }).click();
  await expect(dock.getByRole('button', { name: 'Lower hand' }), 'THE OWN HAND IS NOT SHOWN RAISED').toHaveAttribute('aria-pressed', 'true');
  await expect(panel.locator('[data-panel-person="me"]')).toContainText('You · hand raised');
  expect(state.posted[0], 'THE HAND IS NOT SENT TO THE SERVER').toEqual({ up: true });
  // the animator lowers the pupil's hand from the panel
  await panel.getByRole('button', { name: 'Lower the hand of Person 1' }).click();
  await expect(panel.locator('[data-panel-person="pupil"] [data-panel-hand]'), 'A LOWERED HAND STAYS RAISED').toHaveCount(0);
  expect(state.posted[1]).toEqual({ up: false, party_id: 'pupil' });
  // the server tells the call of another hand: shown as told, the whole list
  await page.evaluate(() => (window as any).__lk.server('hands', { t: 'hands', hands: ['pupil'], version: 20 }));
  await expect(panel.locator('[data-panel-person="pupil"]'), 'THE CALL’S HANDS MESSAGE IS NOT SHOWN').toContainText('hand raised');
  await expect(dock.getByRole('button', { name: 'Raise hand' })).toHaveAttribute('aria-pressed', 'false');
  // a pupil's microphone turned off shows in the panel
  await page.evaluate(() => (window as any).__lk.mute('pupil', true));
  await expect(panel.locator('[data-panel-person="pupil"]'), 'A MUTED MICROPHONE DOES NOT SHOW').toContainText('microphone off');
  // a message from another person (not the server) is not taken, whatever version it claims
  await page.evaluate(() => (window as any).__lk.fromPerson('pupil', 'hands', { t: 'hands', hands: [], version: 99 }));
  await page.waitForTimeout(200);
  await expect(panel.locator('[data-panel-person="pupil"] [data-panel-hand]'), 'A PERSON CHANGES THE HANDS PAST THE SERVER').toHaveCount(1);
  expect(errors).toEqual([]);
});

test('a pupil lowers no one else’s hand and has no lowering in the panel', async ({ page }) => {
  const { dock, errors } = await joined(page, 'pupil', { hands: ['tutor'] });
  await page.evaluate(() => (window as any).__lk.join('tutor'));
  const panel = dock.getByRole('region', { name: 'Who is here' });
  await expect(panel.locator('[data-panel-person="tutor"]')).toContainText('hand raised');
  await expect(panel.getByRole('button', { name: /Lower the hand of/ }), 'A PUPIL MAY LOWER ANOTHER’S HAND').toHaveCount(0);
  expect(errors).toEqual([]);
});

/** The own microphone or camera track now (LiveKit's real track, on Chromium's fake devices). */
const own = (page: Page, src: 'microphone' | 'camera') => page.evaluate((s) => (window as any).__lk.own(s), src);
/** The fake devices of a kind, by label: `[deviceId, label]`. */
const fakes = (page: Page, kind: string) =>
  page.evaluate(async (k) => (await navigator.mediaDevices.enumerateDevices()).filter((d) => d.kind === k && d.deviceId !== 'default').map((d) => [d.deviceId, d.label]), kind);

test('the camera and microphone are changed to other fake devices, and the voice settings ask the microphone again', async ({ page }) => {
  const { dock, errors } = await joined(page, 'tutor', { animator: true });
  const mic = dock.getByRole('combobox', { name: 'Microphone', exact: true });
  await expect.poll(() => mic.locator('option').count(), { message: 'NO MICROPHONE TO CHOOSE' }).toBeGreaterThan(2);
  await expect.poll(async () => (await own(page, 'microphone'))?.live).toBe(true);
  const mics = await fakes(page, 'audioinput');
  const before = (await own(page, 'microphone')).deviceId;
  const other = mics.find(([id]) => id !== before)?.[0];
  expect(other, 'ONE MICROPHONE ONLY AMONG THE FAKE DEVICES').toBeTruthy();
  await mic.selectOption(other!);
  await expect.poll(async () => (await own(page, 'microphone'))?.deviceId, { message: 'THE MICROPHONE IS NOT CHANGED' }).toBe(other);
  const camera = dock.getByRole('combobox', { name: 'Camera', exact: true });
  const cams = await fakes(page, 'videoinput');
  expect(cams.length, 'NO CAMERA TO CHOOSE').toBeGreaterThan(0);
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(true);
  await camera.selectOption(cams[cams.length - 1][0]);
  await expect.poll(async () => (await own(page, 'camera'))?.deviceId, { message: 'THE CAMERA IS NOT CHANGED' }).toBe(cams[cams.length - 1][0]);
  // noise reduction is on at first (as LiveKit asks); off asks the microphone again without it, on the chosen one
  const noise = dock.getByLabel('Reduce background noise');
  await expect(noise).toBeChecked();
  const first = (await calls(page)).find((c) => c[0] === 'microphone') as [string, boolean, Record<string, boolean>];
  expect(first[2], 'THE MICROPHONE IS NOT ASKED FOR NOISE REDUCTION AT FIRST').toMatchObject({ noiseSuppression: true, echoCancellation: true, autoGainControl: true });
  await noise.uncheck();
  await expect.poll(async () => (await own(page, 'microphone'))?.settings.noiseSuppression, { message: 'NOISE REDUCTION OFF DOES NOT ASK THE MICROPHONE AGAIN' }).toBe(false);
  const m = await own(page, 'microphone');
  expect([m.deviceId, m.live], 'NOISE REDUCTION UNDOES THE MICROPHONE CHOICE').toEqual([other, true]);
  await expect(mic).toHaveValue(other!);
  // louder: a gain stage on the microphone, in the page; off again removes it
  await dock.getByLabel('Make my microphone louder').check();
  await expect.poll(async () => (await own(page, 'microphone'))?.processor, { message: 'THE MICROPHONE IS NOT MADE LOUDER' }).toBe('louder');
  await dock.getByLabel('Make my microphone louder').uncheck();
  await expect.poll(async () => (await own(page, 'microphone'))?.processor, { message: 'THE LOUDER MICROPHONE STAYS ON' }).toBe(null);
  expect(errors).toEqual([]);
});

test('the usual device again keeps the microphone and camera on; a device that fails says so and the one before is back', async ({ page }) => {
  const { dock, errors } = await joined(page, 'tutor', { animator: true });
  const mic = dock.getByRole('combobox', { name: 'Microphone', exact: true });
  await expect.poll(async () => (await own(page, 'microphone'))?.live).toBe(true);
  const usual = (await own(page, 'microphone')).deviceId;
  const mics = await fakes(page, 'audioinput');
  const other = mics.find(([id]) => id !== usual)![0];
  await mic.selectOption(other);
  await expect.poll(async () => (await own(page, 'microphone'))?.deviceId).toBe(other);
  await mic.selectOption('');
  await expect.poll(async () => (await own(page, 'microphone'))?.deviceId, { message: 'THE USUAL ONE CUTS THE MICROPHONE OFF' }).toBe(usual);
  expect((await own(page, 'microphone')).live, 'THE USUAL ONE CUTS THE MICROPHONE OFF').toBe(true);
  const camera = dock.getByRole('combobox', { name: 'Camera', exact: true });
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(true);
  const cams = await fakes(page, 'videoinput');
  await camera.selectOption(cams[cams.length - 1][0]);
  await expect.poll(async () => (await own(page, 'camera'))?.deviceId).toBe(cams[cams.length - 1][0]);
  await camera.selectOption('');
  await expect.poll(async () => (await own(page, 'camera'))?.live, { message: 'THE USUAL ONE CUTS THE CAMERA OFF' }).toBe(true);
  // a busy microphone: the person is told, and the one before is back and running
  await page.evaluate((id) => (window as any).__lk.failing.add(id), other);
  await mic.selectOption(other);
  await expect(dock.getByRole('alert'), 'A FAILED DEVICE CHANGE SAYS NOTHING').toContainText('could not be used');
  await expect.poll(async () => (await own(page, 'microphone'))?.live, { message: 'A FAILED DEVICE CHANGE LEAVES NO MICROPHONE' }).toBe(true);
  expect((await own(page, 'microphone')).deviceId).toBe(usual);
  await expect(mic).toHaveValue('');
  expect(errors).toEqual([]);
});

// k-client-diagnostics: a line lost for good is reported once, with LiveKit's reason and the step, never the token.
test('a line that cannot be joined again is reported once, with the reason the provider gave', async ({ page }) => {
  const { dock, state, errors } = await joined(page, 'tutor');
  await page.evaluate(() => ((window as any).__lk.refuse = 99));
  await page.evaluate(() => (window as any).__lk.drop());
  await expect(dock.getByText('The call was cut off.')).toBeVisible({ timeout: 20_000 });
  await expect.poll(() => state.reports.length, 'DIAGNOSTICS: A LINE LOST FOR GOOD IS REPORTED').toBe(1);
  expect(state.reports[0], 'DIAGNOSTICS: A LINE LOST FOR GOOD IS REPORTED').toMatchObject({ kind: 'call', client: 'web', call_step: 'rejoin', call_code: 'serverunreachable' });
  expect(JSON.stringify(state.reports[0]), 'DIAGNOSTICS: NO TOKEN IN A REPORT').not.toMatch(/tutor-\d/);
  expect(errors).toEqual([]);
});

test('after a lost line the call has the hands, the microphone, the louder voice and the devices as they are', async ({ page }) => {
  const { dock, state, errors } = await joined(page, 'tutor', { animator: true });
  const mic = dock.getByRole('combobox', { name: 'Microphone', exact: true });
  await expect.poll(async () => (await own(page, 'microphone'))?.live).toBe(true);
  const mics = await fakes(page, 'audioinput');
  const usual = (await own(page, 'microphone')).deviceId;
  const other = mics.find(([id]) => id !== usual)![0];
  await mic.selectOption(other);
  await expect.poll(async () => (await own(page, 'microphone'))?.deviceId).toBe(other);
  await dock.getByRole('button', { name: 'Raise hand' }).click();
  await expect(dock.getByRole('button', { name: 'Lower hand' })).toBeVisible();
  await dock.getByLabel('Make my microphone louder').check();
  await dock.getByRole('button', { name: 'Mute' }).click();
  // while the line is lost, the tutor's hand is lowered and another pupil's raised (the call heard nothing)
  state.hands = ['pupil2'];
  state.version += 3;
  await page.evaluate(() => (window as any).__lk.drop());
  await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined', { timeout: 10_000 });
  await expect.poll(() => page.evaluate(() => (window as any).__lk.rooms.length)).toBe(2);
  await page.evaluate(() => (window as any).__lk.join('pupil2'));
  const panel = dock.getByRole('region', { name: 'Who is here' });
  await expect(panel.locator('[data-panel-person="pupil2"]'), 'A REJOIN SHOWS THE HANDS FROM BEFORE THE LOST LINE').toContainText('hand raised');
  await expect(dock.getByRole('button', { name: 'Raise hand' }), 'A REJOIN SHOWS THE HANDS FROM BEFORE THE LOST LINE').toBeVisible();
  await dock.getByRole('button', { name: 'Unmute' }).click();
  await expect.poll(async () => (await own(page, 'microphone'))?.live).toBe(true);
  await expect.poll(async () => (await own(page, 'microphone'))?.processor, { message: 'THE LOUDER MICROPHONE IS LOST WITH THE LINE' }).toBe('louder');
  expect((await own(page, 'microphone')).deviceId, 'A REJOIN GOES BACK TO THE USUAL MICROPHONE').toBe(other);
  await expect(mic, 'A REJOIN SHOWS THE USUAL MICROPHONE IN THE LIST').toHaveValue(other);
  expect(errors).toEqual([]);
});

test('without the people panel, raised hands are still counted', async ({ page }) => {
  const { dock, errors } = await joined(page, 'pupil', { controls: ['raise_hand'], hands: ['tutor'] });
  await expect(dock.locator('[data-hands-count]'), 'HANDS ARE NOT SHOWN WITHOUT THE PEOPLE PANEL').toHaveText('Hands raised: 1');
  expect(errors).toEqual([]);
});

test('an answer that arrives after a newer list of hands does not bring the older list back', async ({ page }) => {
  // the tutor raises; their answer is slow; meanwhile a pupil raises and the call hears the newer list
  const { dock, state, errors } = await joined(page, 'tutor', { animator: true, holdAnswerMs: 800 });
  await page.evaluate(() => (window as any).__lk.join('pupil'));
  const panel = dock.getByRole('region', { name: 'Who is here' });
  await dock.getByRole('button', { name: 'Raise hand' }).click();
  await expect.poll(() => state.posted.length).toBe(1);
  const v = state.version;
  await page.evaluate((version) => (window as any).__lk.server('hands', { t: 'hands', hands: ['tutor', 'pupil'], version }), v + 1);
  await expect(panel.locator('[data-panel-person="pupil"]')).toContainText('hand raised');
  // the slow answer (the list before the pupil's hand, an older version) arrives now
  await page.waitForTimeout(1200);
  await expect(panel.locator('[data-panel-person="pupil"] [data-panel-hand]'), 'A LATE LIST OF HANDS BRINGS BACK AN OLDER ONE').toHaveCount(1);
  await expect(dock.getByRole('button', { name: 'Lower hand' })).toBeVisible();
  expect(errors).toEqual([]);
});

test('a hand refused because others wrote at the same moment is asked again', async ({ page }) => {
  const { dock, state, errors } = await joined(page, 'pupil', { contended: 2 });
  await dock.getByRole('button', { name: 'Raise hand' }).click();
  await expect(dock.getByRole('button', { name: 'Lower hand' }), 'A HAND REFUSED AT A BUSY MOMENT IS NOT ASKED AGAIN').toBeVisible();
  expect(state.posted.length).toBe(3);
  await expect(dock.getByRole('alert')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a busy device chosen while off is not used when turned on: the usual one comes on, and the page says so', async ({ page }) => {
  const { dock, errors } = await joined(page, 'tutor', { animator: true });
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(true);
  await expect.poll(async () => (await own(page, 'microphone'))?.live).toBe(true);
  const usualCam = (await own(page, 'camera')).deviceId;
  const usualMic = (await own(page, 'microphone')).deviceId;
  const cam = (await fakes(page, 'videoinput')).find(([id]) => id !== usualCam)?.[0] ?? (await fakes(page, 'videoinput'))[0][0];
  const mic = (await fakes(page, 'audioinput')).find(([id]) => id !== usualMic)![0];
  await page.evaluate((ids) => ids.forEach((id) => (window as any).__lk.failing.add(id)), [cam, mic]);
  // the camera
  await dock.getByRole('button', { name: 'Turn the camera off' }).click();
  await dock.getByRole('combobox', { name: 'Camera', exact: true }).selectOption(cam);
  await dock.getByRole('button', { name: 'Turn the camera on' }).click();
  await expect.poll(async () => (await own(page, 'camera'))?.live, { message: 'A BUSY CAMERA CHOSEN WHILE OFF CANNOT BE TURNED ON' }).toBe(true);
  expect((await own(page, 'camera')).muted).toBe(false);
  await expect(dock.getByRole('button', { name: 'Turn the camera off' })).toBeVisible();
  await expect(dock.getByRole('alert'), 'A BUSY CAMERA CHOSEN WHILE OFF SAYS NOTHING').toContainText('the usual one is on');
  await expect(dock.getByRole('combobox', { name: 'Camera', exact: true })).toHaveValue('');
  // the microphone
  await dock.getByRole('button', { name: 'Mute' }).click();
  await dock.getByRole('combobox', { name: 'Microphone', exact: true }).selectOption(mic);
  await dock.getByRole('button', { name: 'Unmute' }).click();
  await expect.poll(async () => (await own(page, 'microphone'))?.live, { message: 'A BUSY MICROPHONE CHOSEN WHILE MUTED CANNOT BE UNMUTED' }).toBe(true);
  expect((await own(page, 'microphone')).deviceId).toBe(usualMic);
  await expect(dock.getByRole('button', { name: 'Mute' })).toBeVisible();
  expect(errors).toEqual([]);
});

test('the usual device chosen while the camera is off keeps the camera off until it is turned on', async ({ page }) => {
  const { dock, errors } = await joined(page, 'tutor', { animator: true });
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(true);
  const cams = await fakes(page, 'videoinput');
  const camera = dock.getByRole('combobox', { name: 'Camera', exact: true });
  await camera.selectOption(cams[cams.length - 1][0]);
  await expect.poll(async () => (await own(page, 'camera'))?.deviceId).toBe(cams[cams.length - 1][0]);
  await dock.getByRole('button', { name: 'Turn the camera off' }).click();
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(false);
  await camera.selectOption('');
  await page.waitForTimeout(500);
  expect((await own(page, 'camera')).live, 'THE USUAL CAMERA CHOSEN WHILE OFF STARTS THE CAMERA').toBe(false);
  await dock.getByRole('button', { name: 'Turn the camera on' }).click();
  await expect.poll(async () => (await own(page, 'camera'))?.live, { message: 'THE CAMERA DOES NOT COME ON ON THE USUAL ONE' }).toBe(true);
  expect(errors).toEqual([]);
});

test('a camera that cannot come on at all stays shown as off, and the page says so', async ({ page }) => {
  const { dock, errors } = await joined(page, 'tutor', { animator: true });
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(true);
  const cams = (await fakes(page, 'videoinput')).map(([id]) => id);
  const cam = cams[cams.length - 1];
  await dock.getByRole('button', { name: 'Turn the camera off' }).click();
  await dock.getByRole('combobox', { name: 'Camera', exact: true }).selectOption(cam);
  // every camera busy now, the usual one included
  await page.evaluate((ids) => [...ids, 'default'].forEach((id) => (window as any).__lk.failing.add(id)), cams);
  await dock.getByRole('button', { name: 'Turn the camera on' }).click();
  await expect(dock.getByRole('alert'), 'A CAMERA THAT CANNOT COME ON SAYS NOTHING').toContainText('could not be turned on');
  await expect(dock.getByRole('button', { name: 'Turn the camera on' }), 'A CAMERA THAT CANNOT COME ON IS SHOWN AS ON').toBeVisible();
  // the cameras free again: it comes on, and the message goes (review rev8 #123)
  await page.evaluate(() => (window as any).__lk.failing.clear());
  await dock.getByRole('button', { name: 'Turn the camera on' }).click();
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(true);
  await expect(dock.getByRole('alert'), 'A MESSAGE STAYS AFTER IT IS NO LONGER TRUE').toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a camera refusal that comes after the line was lost and joined again changes nothing shown', async ({ page }) => {
  const { dock, errors } = await joined(page, 'tutor', { animator: true });
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(true);
  const cams = (await fakes(page, 'videoinput')).map(([id]) => id);
  await dock.getByRole('button', { name: 'Turn the camera off' }).click();
  // every camera busy, and the refusal slow: the line is lost and joined again while the old connection still waits
  await page.evaluate((ids) => {
    const lk = (window as any).__lk;
    lk.failAfterMs = 1500;
    [...ids, 'default'].forEach((id) => lk.failing.add(id));
  }, cams);
  await dock.getByRole('button', { name: 'Turn the camera on' }).click();
  await page.evaluate(() => {
    const lk = (window as any).__lk;
    lk.failing.clear();
    lk.drop();
  });
  await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined', { timeout: 10_000 });
  await expect.poll(() => page.evaluate(() => (window as any).__lk.rooms.length)).toBe(2);
  await expect.poll(async () => (await own(page, 'camera'))?.live, { message: 'THE NEW CONNECTION’S CAMERA DOES NOT COME ON' }).toBe(true);
  // the old connection's refusal arrives now
  await page.waitForTimeout(2000);
  await expect(dock.getByRole('button', { name: 'Turn the camera off' }), 'A LOST CONNECTION’S REFUSAL SHOWS THE CAMERA OFF').toBeVisible();
  await expect(dock.getByRole('alert'), 'A LOST CONNECTION’S REFUSAL IS SAID').toHaveCount(0);
  expect(errors).toEqual([]);
});

// ---- What is behind the person (row k-call-controls, gap G-TRI-VBG-1). The fake camera shows no person, so the
// segmentation finds only background: a picture fills the frame the camera sends, a blur softens all of it.

/** The pages' policy as the server sends it with a video service (crates/server/src/ui.rs, lesson kvb-1). */
const SERVER_POLICY = "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; img-src 'self' data:; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' ws://127.0.0.1:7880 http://127.0.0.1:7880";
const look = (page: Page) => page.evaluate(() => (window as any).__lk.look('camera')) as Promise<{ r: number; g: number; b: number; edge: number } | null>;
/** How crisp the camera's edges are, on the frame's own size (see fake-livekit.ts: the measure a blur shows in). */
const crisp = async (page: Page) =>
  ((await page.evaluate(() => (window as any).__lk.look('camera', true))) as { crisp: number } | null)?.crisp ?? Infinity;
/** The camera sends the classroom picture (flat red, fixtures/tenants/oakridge-tutoring/assets/backgrounds). */
const red = async (page: Page) => {
  const f = await look(page);
  return !!f && f.r > 150 && f.g < 90 && f.b < 90;
};
const blue = async (page: Page) => {
  const f = await look(page);
  return !!f && f.b > 150 && f.r < 90;
};

test('the agency’s pictures are offered as the join answer names them, only those with a file', async ({ page }) => {
  const { dock, errors } = await joined(page, 'pupil', { backgrounds: ['library', 'garden', 'classroom'] });
  const choice = dock.getByRole('combobox', { name: 'Background' });
  await expect(choice).toBeVisible();
  // the tenant's own names for its pictures (its i18n), in the answer's order; garden has no file in the theme
  await expect(choice.locator('option'), 'THE CALL OFFERS A PICTURE WITHOUT A FILE').toHaveText(['As it is', 'Blurred', 'Library', 'Classroom']);
  await expect(choice).toHaveValue('none');
  expect(errors).toEqual([]);
});

test('a picture goes behind the person under the server’s policy, from the app’s own files; then a blur, then as it is', async ({ page }) => {
  test.slow(); // its waits alone add up to most of the default minute
  const away: string[] = [];
  page.on('request', (r) => void (new URL(r.url()).origin !== new URL(WEB).origin && !r.url().startsWith('ws:') && away.push(r.url())));
  const { dock, errors } = await joined(page, 'pupil', { backgrounds: ['classroom', 'library'], policy: SERVER_POLICY });
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(true);
  // the segmentation's files are next to the app: the wasm as wasm (the browser compiles it as it streams)
  const served = await page.evaluate(async () =>
    Promise.all(['mediapipe/wasm/vision_wasm_internal.wasm', 'mediapipe/wasm/vision_wasm_internal.js', 'mediapipe/selfie_segmentation.tflite'].map(async (f) => {
      const r = await fetch(f);
      return [r.status, r.headers.get('content-type')?.split(';')[0]];
    })),
  );
  // (the model's type is the server's: octet-stream, crates/server/src/ui.rs; the test server names none)
  expect(served.map(([status, type], i) => (i < 2 ? [status, type] : [status])), 'THE SEGMENTATION FILES ARE NOT SERVED WITH THE APP').toEqual([[200, 'application/wasm'], [200, 'text/javascript'], [200]]);
  const raw = (await look(page))!;
  expect(raw, 'THE CAMERA SENDS NOTHING').not.toBeNull();
  const edges = await crisp(page);
  const choice = dock.getByRole('combobox', { name: 'Background' });
  await choice.selectOption({ label: 'Classroom' });
  // the background takes seconds on a loaded machine, before or after the processor attaches (6 runs at once, #412):
  // both this wait and the picture's are sized for it
  await expect.poll(async () => (await own(page, 'camera'))?.processor, { message: 'NO BACKGROUND PROCESSOR ON THE CAMERA', timeout: 20_000 }).toBe('call-background');
  await expect.poll(() => red(page), { message: 'THE PICTURE IS NOT BEHIND THE PERSON', timeout: 20_000 }).toBe(true);
  // another picture: the same processor, switched
  await choice.selectOption({ label: 'Library' });
  await expect.poll(() => blue(page), { message: 'THE OTHER PICTURE IS NOT PUT', timeout: 10_000 }).toBe(true);
  // a blur: the whole frame softer than the camera's own
  await choice.selectOption({ label: 'Blurred' });
  await expect.poll(async () => (await crisp(page)) < edges / 4, { message: 'THE BACKGROUND IS NOT BLURRED', timeout: 10_000 }).toBe(true);
  // as it is: no processor, the camera's own frame again
  await choice.selectOption({ label: 'As it is' });
  await expect.poll(async () => (await own(page, 'camera'))?.processor, { message: 'THE BACKGROUND STAYS AFTER "AS IT IS"' }).toBe(null);
  expect(away, 'THE SEGMENTATION IS FETCHED FROM ELSEWHERE').toEqual([]);
  expect(errors).toEqual([]);
});

test('the picture stays through a camera change, the camera off and on, and a rejoin; one chosen while off comes with the camera', async ({ page }) => {
  const { dock, errors } = await joined(page, 'tutor', { animator: true, backgrounds: ['classroom'] });
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(true);
  const camOff = dock.getByRole('button', { name: 'Turn the camera off' });
  // chosen while the camera is off: noted, and on with the camera
  await camOff.click();
  await dock.getByRole('combobox', { name: 'Background' }).selectOption({ label: 'Classroom' });
  await page.waitForTimeout(300);
  expect((await own(page, 'camera'))?.live, 'A BACKGROUND CHOSEN WHILE OFF TURNS THE CAMERA ON').toBe(false);
  await dock.getByRole('button', { name: 'Turn the camera on' }).click();
  await expect.poll(() => red(page), { message: 'A BACKGROUND CHOSEN WHILE OFF DOES NOT COME WITH THE CAMERA', timeout: 20_000 }).toBe(true);
  // another camera
  const cams = await fakes(page, 'videoinput');
  await dock.getByRole('combobox', { name: 'Camera', exact: true }).selectOption(cams[cams.length - 1][0]);
  await expect.poll(async () => (await own(page, 'camera'))?.deviceId).toBe(cams[cams.length - 1][0]);
  await expect.poll(() => red(page), { message: 'THE PICTURE IS LOST WITH A CAMERA CHANGE', timeout: 10_000 }).toBe(true);
  // off and on again
  await camOff.click();
  await dock.getByRole('button', { name: 'Turn the camera on' }).click();
  await expect.poll(() => red(page), { message: 'THE PICTURE IS LOST WITH THE CAMERA OFF AND ON', timeout: 10_000 }).toBe(true);
  // the line lost: the new connection's camera is a new track
  await page.evaluate(() => (window as any).__lk.drop());
  await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined', { timeout: 10_000 });
  await expect.poll(() => page.evaluate(() => (window as any).__lk.rooms.length)).toBe(2);
  await expect.poll(() => red(page), { message: 'THE PICTURE IS LOST WITH THE LINE', timeout: 20_000 }).toBe(true);
  await expect(dock.getByRole('combobox', { name: 'Background' })).toHaveValue('picture:classroom');
  // "as it is" chosen while the camera is off: the picture is gone when it comes back (review rev5 #128)
  await camOff.click();
  await dock.getByRole('combobox', { name: 'Background' }).selectOption({ label: 'As it is' });
  await dock.getByRole('button', { name: 'Turn the camera on' }).click();
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(true);
  await expect.poll(async () => (await own(page, 'camera'))?.processor, { message: 'THE PICTURE STAYS AFTER "AS IT IS" CHOSEN WHILE OFF' }).toBe(null);
  await expect.poll(() => red(page), { timeout: 10_000 }).toBe(false);
  expect(errors).toEqual([]);
});

test('where the background cannot be made, the page says so and the camera stays as it was', async ({ page }) => {
  // the pages' policy without a video service: no WebAssembly may be compiled
  const closed = "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; img-src 'self' data:";
  const { dock, errors } = await joined(page, 'pupil', { backgrounds: ['classroom'], policy: closed });
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(true);
  const choice = dock.getByRole('combobox', { name: 'Background' });
  await choice.selectOption({ label: 'Classroom' });
  await expect(dock.getByRole('alert'), 'A BACKGROUND THAT COULD NOT BE PUT SAYS NOTHING').toContainText('The background could not be changed.', { timeout: 20_000 });
  await expect(choice, 'A BACKGROUND THAT COULD NOT BE PUT IS SHOWN AS PUT').toHaveValue('none');
  expect((await own(page, 'camera'))?.processor).toBe(null);
  expect((await own(page, 'camera'))?.live, 'THE CAMERA IS LOST WITH THE BACKGROUND').toBe(true);
  expect(errors).toEqual([]);
});


test('a background chosen while the camera is off that cannot be made is said when the camera comes on', async ({ page }) => {
  // the pages' policy without a video service: no WebAssembly may be compiled (review rev5 #128)
  const closed = "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; img-src 'self' data:";
  const { dock, errors } = await joined(page, 'pupil', { backgrounds: ['classroom'], policy: closed });
  await expect.poll(async () => (await own(page, 'camera'))?.live).toBe(true);
  await dock.getByRole('button', { name: 'Turn the camera off' }).click();
  const choice = dock.getByRole('combobox', { name: 'Background' });
  await choice.selectOption({ label: 'Classroom' });
  await dock.getByRole('button', { name: 'Turn the camera on' }).click();
  await expect(dock.getByRole('alert'), 'A BACKGROUND CHOSEN WHILE OFF THAT COULD NOT BE PUT SAYS NOTHING').toContainText('The background could not be changed.', { timeout: 20_000 });
  await expect(choice, 'A BACKGROUND CHOSEN WHILE OFF THAT COULD NOT BE PUT IS SHOWN AS PUT').toHaveValue('none');
  expect((await own(page, 'camera'))?.processor).toBe(null);
  expect((await own(page, 'camera'))?.live, 'THE CAMERA IS LOST WITH THE BACKGROUND').toBe(true);
  expect(errors).toEqual([]);
});
