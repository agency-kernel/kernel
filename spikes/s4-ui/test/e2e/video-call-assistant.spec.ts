// The session assistant beside the call (f-ai-assistant, part 2): a person whose join answer offers it
// (`room.assistant`) gets four suggested questions and a box once joined; each question goes with the conversation so
// far, the answer is shown, and a refusal says so and keeps the question. Nobody else gets it, a watcher never. The
// LiveKit client is the stand-in served in place of its chunk (`fake-livekit.ts`); the routes are stand-ins answering
// as the server.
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

const OFFERED_ROOM = {
  room: { service: 'livekit', url: 'ws://127.0.0.1:7880', token: 'tutor-1', screen_share: true, reconnect: { attempts: 3 }, controls: ['people', 'raise_hand'], backgrounds: [], hands: [], hands_version: 1, rating: false, assistant: true },
  closes_at: '2026-12-01T15:15:00Z',
};

/** The call page of session o1 as `role`. The join route gives the coordinator nothing (not in the call: not found)
 * and the tutor what `join` says (a room that asks to rate, by default); the rating route answers as `rate` says, and
 * each body sent to it is kept; the watch route answers as `watch` says. */
async function open(page: Page, role: 'coordinator' | 'tutor', join: Watch = () => [200, OFFERED_ROOM], ask: Watch = () => [200, { text: 'Three key points: ...', cut_short: false }], watch: Watch = () => [200, WATCHER_ROOM()]) {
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
    if (kind === 'occurrences' && entity === 'o1' && id === 'assistant') {
      sent.push(route.request().postDataJSON());
      const [status, body] = ask(sent.length);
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


/** Joins the call as the tutor; returns the call page's parts and the assistant beside the call. */
async function joined(page: Page, join?: Watch, ask?: Watch) {
  const o = await open(page, 'tutor', join, ask);
  await expect(o.region).toHaveAttribute('data-phase', 'ready');
  await o.region.getByRole('button', { name: 'Join the call' }).click();
  await expect(o.dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined');
  return { ...o, assistant: o.dock.locator('[data-call-assistant]') };
}

const said = (...m: [string, string][]) => ({ messages: m.map(([from, text]) => ({ from, text })) });

test('the person the join answer offers it asks a suggested question, then their own, with the conversation', async ({ page }) => {
  const { assistant, sent, errors } = await joined(page, undefined, (n) => [200, { text: n === 1 ? 'Three key points: ...' : 'Try these exercises: ...', cut_short: false }]);
  await expect(assistant, 'THE ASSISTANT NOT OFFERED TO THE PERSON THE JOIN ANSWER NAMES').toBeVisible();
  const suggestions = assistant.getByRole('group', { name: 'Suggested questions' }).getByRole('button');
  await expect(suggestions).toHaveText(['Suggest adapted exercises', 'What are the key points?', 'Which points should be revisited?', 'Give me teaching tips']);
  expect(sent, 'A QUESTION SENT BEFORE ONE WAS ASKED').toEqual([]);
  await assistant.getByRole('button', { name: 'What are the key points?' }).click();
  await expect(assistant.locator('[data-from="assistant"]')).toContainText('Three key points: ...');
  expect(sent).toEqual([said(['person', 'What are the key points?'])]);
  await assistant.getByLabel('Your question').fill('And for a younger pupil?');
  await assistant.getByRole('button', { name: 'Ask', exact: true }).click();
  await expect(assistant.locator('[data-from="assistant"]').nth(1)).toContainText('Try these exercises: ...');
  expect(sent[1], 'THE CONVERSATION DOES NOT GO WITH THE QUESTION').toEqual(
    said(['person', 'What are the key points?'], ['assistant', 'Three key points: ...'], ['person', 'And for a younger pupil?']),
  );
  await expect(assistant.getByLabel('Your question')).toHaveValue('');
  expect(errors).toEqual([]);
});

test('a refusal says so, keeps the question in the box and takes it out of the conversation', async ({ page }) => {
  const { assistant, sent } = await joined(page, undefined, () => [409, { code: 'ai.switched_off', status: 409, errors: [{ code: 'ai.switched_off', params: {} }] }]);
  await assistant.getByLabel('Your question').fill('Key points?');
  await assistant.getByRole('button', { name: 'Ask', exact: true }).click();
  await expect(assistant.getByRole('alert')).toHaveText('The session assistant is switched off for your organisation.');
  await expect(assistant.getByLabel('Your question'), 'THE REFUSED QUESTION IS LOST').toHaveValue('Key points?');
  await expect(assistant.locator('[data-from]'), 'A REFUSED QUESTION STAYS IN THE CONVERSATION').toHaveCount(0);
  expect(sent).toHaveLength(1);
});

test('nobody the join answer does not offer it gets it, and nothing is sent', async ({ page }) => {
  const room = { ...OFFERED_ROOM, room: { ...OFFERED_ROOM.room, assistant: false } };
  const { assistant, dock, sent } = await joined(page, () => [200, room]);
  await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined');
  await page.waitForTimeout(300);
  await expect(assistant, 'THE ASSISTANT OFFERED TO A PERSON THE JOIN ANSWER DOES NOT NAME').toHaveCount(0);
  expect(sent).toEqual([]);
});

test('the panel is shown once joined, and its conversation outlives a lost line and a new try', async ({ page }) => {
  // one try to join again after a loss, so a lost line ends in "Try again" quickly
  const room = { ...OFFERED_ROOM, room: { ...OFFERED_ROOM.room, reconnect: { attempts: 1 } } };
  const o = await open(page, 'tutor', () => [200, room]);
  const assistant = o.dock.locator('[data-call-assistant]');
  const live = o.dock.locator('[data-call-live]');
  await expect(o.region).toHaveAttribute('data-phase', 'ready');
  // the first join is refused: the call is not joined, and the panel is not shown
  await page.evaluate(() => ((window as any).__lk = { calls: [], rooms: [], failing: new Set(), refuse: 1 }));
  await o.region.getByRole('button', { name: 'Join the call' }).click();
  await expect(live).toHaveAttribute('data-call-live', 'failed');
  await expect(assistant, 'THE ASSISTANT SHOWN BEFORE THE CALL IS JOINED').toBeHidden();
  await o.dock.getByRole('button', { name: 'Try again' }).click();
  await expect(live).toHaveAttribute('data-call-live', 'joined');
  await assistant.getByRole('button', { name: 'What are the key points?' }).click();
  await expect(assistant.locator('[data-from="assistant"]')).toContainText('Three key points: ...');
  // the line lost, and its one new try refused: the panel is hidden, then shown again with the conversation
  await page.evaluate(() => {
    const lk = (window as any).__lk;
    lk.refuse = 1;
    lk.drop();
  });
  await expect(live).toHaveAttribute('data-call-live', 'dropped');
  await expect(assistant, 'THE ASSISTANT SHOWN WHILE THE LINE IS DOWN').toBeHidden();
  await o.dock.getByRole('button', { name: 'Try again' }).click();
  await expect(live).toHaveAttribute('data-call-live', 'joined');
  await expect(assistant.locator('[data-from="assistant"]'), 'THE CONVERSATION LOST WITH THE LINE').toContainText('Three key points: ...');
  expect(o.sent).toHaveLength(1);
});

test('in the small window the panel is not shown and Leave stays in reach; back on the call the conversation is there', async ({ page }) => {
  const LONG = 'x'.repeat(160);
  const answer = `Key points:\n- one\n- two\nSee ${LONG}`;
  const { assistant, dock, errors } = await joined(page, undefined, () => [200, { text: answer, cut_short: false }]);
  for (let i = 0; i < 4; i++) {
    await assistant.getByRole('button', { name: 'What are the key points?' }).click();
    await expect(assistant.locator('[data-from="assistant"]')).toHaveCount(i + 1);
  }
  // an answer keeps its lines, and a long word wraps inside the panel
  const said = assistant.locator('[data-from="assistant"]').first();
  const box = await said.evaluate((li: HTMLElement) => ({ lines: li.innerText.split('\n').length, width: li.scrollWidth, panel: li.closest('section')!.clientWidth }));
  expect(box.lines, "AN ANSWER'S LINES ARE LOST").toBeGreaterThanOrEqual(4);
  expect(box.width, 'A LONG WORD WIDENS THE PANEL').toBeLessThanOrEqual(box.panel);
  await page.evaluate(() => (window.location.hash = '#/page.home'));
  await expect(dock).toHaveAttribute('data-call-dock', 'mini');
  await expect(assistant, 'THE ASSISTANT SHOWN IN THE SMALL WINDOW').toBeHidden();
  const leave = dock.getByRole('button', { name: 'Leave the call' });
  await expect(leave, 'LEAVE OUT OF REACH IN THE SMALL WINDOW').toBeInViewport();
  await dock.getByRole('button', { name: 'Back to the call' }).click();
  await expect(dock).toHaveAttribute('data-call-dock', 'full');
  await expect(assistant).toBeVisible();
  await expect(assistant.locator('[data-from="assistant"]'), 'THE CONVERSATION LOST WITH THE SMALL WINDOW').toHaveCount(4);
  expect(errors).toEqual([]);
});
