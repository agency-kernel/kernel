// The call's chat (row k-call-chat-files, part 1): shown beside the call once joined, read again when the call tells
// of a new message (the server's notice on the `chat` topic, row k-call-chat-trace part 2) and now and then besides, each message shown as the call shows its author ("You", the
// call's label, or someone no longer in the call); a person who may write sends, a watcher only reads, a "not found"
// shows no chat at all. The LiveKit client is the stand-in served in place of its chunk (`fake-livekit.ts`); the
// routes are stand-ins answering as the server.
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

// the tutor joins as `tutor` (the stand-in names a person by their token's first part)
const ROOM = {
  room: { service: 'livekit', url: 'ws://127.0.0.1:7880', token: 'tutor-1', screen_share: true, reconnect: { attempts: 3 }, controls: [], backgrounds: [], hands: [], hands_version: 1 },
  closes_at: '2026-12-01T15:15:00Z',
};
const WATCHER_ROOM = {
  room: { service: 'livekit', url: 'ws://127.0.0.1:7880', token: 'coord-1', watcher: true, shown: true, reconnect: { attempts: 3 }, expires_at: '2026-12-01T15:00:00Z' },
  closes_at: '2026-12-01T15:15:00Z',
};
type Msg = { id: string; by: string; body: string; sent_at: string };
const msg = (n: number, by: string, body: string): Msg => ({ id: `m${String(n).padStart(3, '0')}`, by, body, sent_at: '2026-12-01T14:30:00+00:00' });

/** A chat as the server keeps it: its messages, who may write, the limit; `send` answers a POST (default: kept and
 * answered as the server does), and `read` may answer a read otherwise (default: the chat). */
type Server = {
  messages: Msg[];
  mayWrite: boolean;
  max: number;
  send?: (body: string) => [number, unknown] | undefined;
  read?: () => [number, unknown] | undefined;
  /** How long the n-th read (from 1) or a send takes to be answered, in ms; the answer is the one at the asking. */
  slow?: { read?: (n: number) => number; send?: number };
};
const later = (ms: number | undefined) => (ms ? new Promise((done) => setTimeout(done, ms)) : Promise.resolve());

async function open(page: Page, role: 'coordinator' | 'tutor', chat: Server) {
  const asked = { read: 0, answered: 0 };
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
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'occurrences' && entity === 'o1' && id === 'watch') return json(route, 200, WATCHER_ROOM);
    if (kind === 'occurrences' && id === 'join') return role === 'coordinator' ? json(route, 404, { code: 'record.not_found' }) : json(route, 200, ROOM);
    if (kind === 'occurrences' && entity === 'o1' && id === 'chat') {
      if (route.request().method() === 'POST') {
        const b = route.request().postDataJSON();
        sent.push(b);
        const answer = chat.send?.(b.body);
        await later(chat.slow?.send);
        if (answer) return json(route, answer[0], answer[1]);
        const m = msg(chat.messages.length + 1, 'tutor', String(b.body).trim());
        chat.messages.push(m);
        return json(route, 201, m);
      }
      const n = ++asked.read;
      const answer = chat.read?.() ?? [200, { messages: [...chat.messages], may_write: chat.mayWrite, max_chars: chat.max }];
      await later(chat.slow?.read?.(n));
      await json(route, answer[0], answer[1]);
      asked.answered++;
      return;
    }
    if (kind === 'occurrences' && id === 'board') return json(route, 404, { code: 'record.not_found' });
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

async function joined(page: Page, chat: Server) {
  const o = await open(page, 'tutor', chat);
  await expect(o.region).toHaveAttribute('data-phase', 'ready');
  await o.region.getByRole('button', { name: 'Join the call' }).click();
  await expect(o.dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined');
  return { ...o, chat: o.dock.getByRole('region', { name: 'Chat' }) };
}

const lines = (chat: ReturnType<Page['locator']>) => chat.locator('[data-chat-message]').evaluateAll((li) => li.map((x) => x.textContent));

test('a person in the call reads the chat, sends a message, and sees the others’ as the call shows them', async ({ page }) => {
  const server: Server = { messages: [msg(1, 'pupil', 'Hello'), msg(2, 'gone', 'Bye')], mayWrite: true, max: 1000 };
  const { chat, sent, errors } = await joined(page, server);
  await page.evaluate(() => (window as any).__lk.join('pupil'));
  await expect(chat, 'NO CHAT IN THE CALL').toBeVisible();
  await expect(chat).toHaveAttribute('data-call-chat', 'write');
  // the pupil is the call's first person; the one who left is said to be gone, never named
  await expect.poll(() => lines(chat), { message: 'NOT AS THE CALL SHOWS PEOPLE' }).toEqual(['Person 1Hello', 'Someone no longer in the callBye']);
  await chat.getByRole('textbox', { name: 'Write a message' }).fill('  Can you hear me?  ');
  await chat.getByRole('button', { name: 'Send' }).click();
  await expect(chat.locator('[data-chat-mine]'), 'ONE’S OWN MESSAGE NOT SHOWN AS ONE’S OWN').toHaveText('YouCan you hear me?');
  await expect(chat.getByRole('textbox', { name: 'Write a message' }), 'THE BOX KEPT THE MESSAGE SENT').toHaveValue('');
  expect(sent, 'NOT THE MESSAGE WRITTEN').toEqual([{ body: '  Can you hear me?  ' }]);
  // a message another person sends: the call tells of it, and the chat is read at once (long before the safety read)
  server.messages.push(msg(4, 'pupil', 'Yes!'));
  await page.evaluate(() => (window as any).__lk.server('chat', { t: 'message', id: 'm004', sent_at: '2026-12-01T14:31:00+00:00' }));
  await expect.poll(() => lines(chat), { timeout: 2000, message: 'A NEW MESSAGE NOT SHOWN ON ITS NOTICE' }).toContain('Person 1Yes!');
  // shown once, even though the read brought the message sent here again
  await expect(chat.locator('[data-chat-message]')).toHaveCount(4);
  expect(errors).toEqual([]);
});

test('only the server’s notice reads the chat again: not a person’s message, nor anything else on the topic', async ({ page }) => {
  const server: Server = { messages: [msg(1, 'pupil', 'Hello')], mayWrite: true, max: 1000 };
  const { chat, asked } = await joined(page, server);
  await expect(chat.locator('[data-chat-message]')).toHaveCount(1);
  const before = asked.read;
  await page.evaluate(() => (window as any).__lk.fromPerson('pupil', 'chat', { t: 'message', id: 'm002' }));
  await page.evaluate(() => (window as any).__lk.server('chat', { t: 'hands', id: 'm002' }));
  await page.evaluate(() => (window as any).__lk.server('board', { t: 'message', id: 'm002' }));
  await page.waitForTimeout(500);
  expect(asked.read, 'THE CHAT READ ON SOMETHING ELSE THAN THE SERVER’S NOTICE').toBe(before);
  await page.evaluate(() => (window as any).__lk.server('chat', { t: 'message', id: 'm002' }));
  await expect.poll(() => asked.read, { timeout: 2000, message: 'THE SERVER’S NOTICE DOES NOT READ THE CHAT' }).toBe(before + 1);
});

test('a refused message says why and keeps what was written', async ({ page }) => {
  const server: Server = {
    messages: [],
    mayWrite: true,
    max: 10,
    send: (b) => (b.trim() ? [422, { code: 'call.chat_too_long', params: { max: '10' } }] : [422, { code: 'call.chat_empty' }]),
  };
  const { chat, errors } = await joined(page, server);
  await expect(chat.getByText('No message yet.')).toBeVisible();
  const box = chat.getByRole('textbox', { name: 'Write a message' });
  await expect(box, 'THE BOX IGNORES THE AGENCY’S LIMIT').toHaveAttribute('maxlength', '10');
  await chat.getByRole('button', { name: 'Send' }).click();
  await expect(chat.getByRole('alert'), 'AN EMPTY MESSAGE NOT SAID').toHaveText('Write something first.');
  await box.fill('too long');
  await chat.getByRole('button', { name: 'Send' }).click();
  await expect(chat.getByRole('alert'), 'THE LIMIT NOT SAID').toHaveText('This message is too long: 10 characters at most.');
  await expect(box, 'A REFUSED MESSAGE LOST').toHaveValue('too long');
  await expect(chat.locator('[data-chat-message]'), 'A REFUSED MESSAGE SHOWN').toHaveCount(0);
  expect(errors).toEqual([]);
});

test('no chat for this person: nothing is shown, and a chat taken away while open goes away', async ({ page }) => {
  let off = true;
  const server: Server = { messages: [msg(1, 'pupil', 'Hello')], mayWrite: true, max: 1000, read: () => (off ? [404, { code: 'record.not_found' }] : undefined) };
  const { chat, dock, asked, errors } = await joined(page, server);
  await expect.poll(() => asked.read).toBeGreaterThan(0);
  await expect(chat, 'A CHAT SHOWN THAT THE SERVER DOES NOT GIVE').toHaveCount(0);
  // switched on: shown with the next read (the safety read: no message tells of it); then off again (the call ended,
  // the agency turned it off): gone at the next read, here on a notice
  off = false;
  await expect(chat, 'A CHAT TURNED ON NEVER SHOWN').toBeVisible({ timeout: 20000 });
  off = true;
  await page.evaluate(() => (window as any).__lk.server('chat', { t: 'message', id: 'm009' }));
  await expect(chat, 'A CHAT TAKEN AWAY STAYS SHOWN').toHaveCount(0, { timeout: 2000 });
  await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined');
  expect(errors).toEqual([]);
});

test('a watcher reads the chat and has nothing to write with', async ({ page }) => {
  const server: Server = { messages: [msg(1, 'tutor', 'Hello')], mayWrite: false, max: 1000 };
  const { region, dock, sent, errors } = await open(page, 'coordinator', server);
  await region.getByRole('button', { name: 'Watch the call' }).click();
  await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined');
  const chat = dock.getByRole('region', { name: 'Chat' });
  await expect(chat, 'A WATCHER DOES NOT READ THE CHAT').toHaveAttribute('data-call-chat', 'read');
  await expect(chat.locator('[data-chat-message]')).toHaveCount(1);
  await expect(chat.getByRole('textbox'), 'A WATCHER HAS A BOX TO WRITE IN').toHaveCount(0);
  await expect(chat.getByRole('button', { name: 'Send' })).toHaveCount(0);
  expect(sent).toEqual([]);
  expect(errors).toEqual([]);
});

test('what is typed while a message is on its way stays in the box', async ({ page }) => {
  const server: Server = { messages: [], mayWrite: true, max: 1000, slow: { send: 1500 } };
  const { chat } = await joined(page, server);
  const box = chat.getByRole('textbox', { name: 'Write a message' });
  await box.fill('first');
  await box.press('Enter');
  await box.fill('and then');
  await expect(chat.locator('[data-chat-mine]')).toHaveText('Youfirst');
  await expect(box, 'WORDS TYPED DURING A SEND ERASED').toHaveValue('and then');
});

test('on a slow line, reads that take longer than the time between two notices still show the chat', async ({ page }) => {
  const server: Server = { messages: [msg(1, 'pupil', 'Hello')], mayWrite: true, max: 1000, slow: { read: () => 3500 } };
  const { chat } = await joined(page, server);
  // a notice every second while each read takes 3.5 s: every read is overtaken by the next before it is answered
  for (let i = 0; i < 6; i++) {
    await page.evaluate((n) => (window as any).__lk.server('chat', { t: 'message', id: `m${100 + n}` }), i);
    await page.waitForTimeout(1000);
  }
  await expect(chat, 'A SLOW LINE NEVER SHOWS THE CHAT').toBeVisible({ timeout: 8000 });
});

test('a read answered late never takes back a message a send just showed', async ({ page }) => {
  // the second read is asked before the send and answered after it, with the chat as it was when asked
  const server: Server = { messages: [], mayWrite: true, max: 1000, slow: { read: (n) => (n === 2 ? 2000 : n > 2 ? 1500 : 0) } };
  // (the reads after it take 1.5 s, so the late answer is the last one for a while)
  const { chat, asked } = await joined(page, server);
  await expect(chat).toBeVisible();
  await page.evaluate(() => (window as any).__lk.server('chat', { t: 'message', id: 'm009' }));
  await expect.poll(() => asked.read, { timeout: 2000 }).toBe(2);
  const box = chat.getByRole('textbox', { name: 'Write a message' });
  await box.fill('just now');
  await box.press('Enter');
  await expect(chat.locator('[data-chat-mine]')).toHaveText('Youjust now');
  await expect.poll(() => asked.answered, { timeout: 4000, intervals: [25] }).toBe(2);
  await page.waitForTimeout(150);
  await expect(chat.locator('[data-chat-mine]'), 'A LATE READ TOOK BACK A MESSAGE SENT').toHaveText('Youjust now', { timeout: 100 });
});

test('back on the line after a loss, the messages sent meanwhile are read at once', async ({ page }) => {
  const server: Server = { messages: [msg(1, 'pupil', 'Hello')], mayWrite: true, max: 1000 };
  const { chat, dock, errors } = await joined(page, server);
  await expect.poll(() => lines(chat)).toHaveLength(1);
  await page.evaluate(() => (window as any).__lk.drop());
  // a message sent while the line is lost: its notice never reaches this call
  server.messages.push(msg(3, 'pupil', 'Are you back?'));
  await expect(dock.locator('[data-call-live]')).toHaveAttribute('data-call-live', 'joined', { timeout: 20_000 });
  await expect.poll(() => lines(chat), { timeout: 3000, message: 'A MESSAGE SENT DURING THE LOSS WAITS FOR THE SAFETY READ' }).toHaveLength(2);
  expect(errors).toEqual([]);
});
