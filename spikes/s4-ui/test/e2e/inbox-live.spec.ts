// The inbox keeps itself up to date (k-inbox-live), on the records tenant with a stand-in for `/v1/inbox` that two
// browsers share: a message sent while both are open shows in both without a reload, with its count on the bell; "mark
// all as read" in one clears the other; a message opens the session it is about; one whose session the reader lost
// says it is gone.
import { expect, test, type Browser, type Page } from '@playwright/test';
import { signIn } from '../sign-in';
import { meta } from './blueprints';
import { DEV, url, WEB } from './util';

const SESSIONS = { tenant: 'oakridge-tutoring', roles: 'tutor', route: 'page.sessions' };
type Row = { id: string; record_id: string; at: string; read: boolean; lost?: boolean };
/** `cap`: how many one read answers; `asked`: the last message shown when older ones were asked for. */
type Server = { rows: Row[]; reads: number; until: unknown[]; cap?: number; asked?: (string | null)[] };

const item = (r: Row) => ({ id: r.id, entity: 'occurrence', record_id: r.record_id, template: 'message.occurrence.cancelled', params: { title: `Session ${r.id}`, starts_at: '10:00' }, sent_at: r.at, read_at: r.read ? r.at : null, read: r.read });

async function browserOf(browser: Browser, base: string, server: Server): Promise<Page> {
  const page = await (await browser.newContext({ viewport: { width: 1400, height: 900 } })).newPage();
  await page.route('**/v1/**', async (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const json = (status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
    if (u.pathname === '/v1/inbox') {
      server.reads += 1;
      const rows = server.rows.filter((r) => !r.lost && !(u.searchParams.get('unread') === 'true' && r.read));
      const before = u.searchParams.get('before_id');
      if (before) server.asked?.push(before);
      const from = rows.findIndex((r) => r.id === before) + 1;
      const cap = server.cap ?? rows.length;
      return json(200, { items: rows.slice(from, from + cap).map(item), more: rows.length > from + cap, refresh_seconds: 1 });
    }
    if (u.pathname === '/v1/inbox/read-all') {
      const { until } = JSON.parse(req.postData() || '{}');
      server.until.push(until);
      const hit = server.rows.filter((r) => !r.read && !r.lost && (!until || r.at <= until));
      hit.forEach((r) => (r.read = true));
      return json(200, { marked: hit.length, more: false });
    }
    const mark = /^\/v1\/inbox\/([^/]+)\/(read|unread)$/.exec(u.pathname);
    if (mark) {
      const r = server.rows.find((x) => x.id === mark[1] && !x.lost);
      if (!r) return json(404, { code: 'record.not_found', params: {}, status: 404 });
      r.read = mark[2] === 'read';
      return json(200, item(r));
    }
    const entity = /^\/v1\/meta\/([^/]+)$/.exec(u.pathname);
    return json(200, entity ? meta(entity[1]) : { items: [], total: 0 });
  });
  await signIn(page, 'tok');
  await page.goto(url(base, SESSIONS, 'web-1'));
  await page.locator('.app[data-state="ready"]').waitFor();
  return page;
}
const items = (page: Page) => page.locator('[data-node="inbox"] .inbox-item');
const count = (page: Page) => page.locator('[data-node="inbox"] .inbox-count');

for (const [kind, base] of [['preview', WEB], ['dev (StrictMode)', DEV]] as const) {
  test(`(inbox live) ${kind}: a second browser sees the new message, and the first one's "mark all as read"`, async ({ browser }) => {
    const server: Server = { rows: [{ id: 'm1', record_id: 's1', at: '2026-12-01T08:00:00Z', read: false }], reads: 0, until: [] };
    const [a, b] = [await browserOf(browser, base, server), await browserOf(browser, base, server)];
    for (const p of [a, b]) await expect(items(p)).toHaveCount(1);

    server.rows.unshift({ id: 'm2', record_id: 's2', at: '2026-12-02T08:00:00Z', read: false });
    for (const p of [a, b]) {
      await expect(items(p), 'a new message shows without a reload').toHaveCount(2);
      await expect(items(p).first()).toContainText('Session m2');
      await expect(count(p)).toHaveText('2 unread');
    }

    await a.getByRole('button', { name: 'Mark all as read' }).click();
    for (const p of [a, b]) {
      await expect(count(p), 'mark all reaches every open browser').toHaveCount(0);
      await expect(p.getByRole('button', { name: 'Mark all as read' })).toHaveCount(0);
    }
    expect(server.until, 'up to the newest one shown').toEqual(['2026-12-02T08:00:00Z']);
  });
}

test('(inbox live) a message opens the session it is about; one whose session is lost says it is gone', async ({ browser }) => {
  const server: Server = { rows: [{ id: 'm2', record_id: 's2', at: '2026-12-02T08:00:00Z', read: false }, { id: 'm1', record_id: 's1', at: '2026-12-01T08:00:00Z', read: false }], reads: 0, until: [] };
  const page = await browserOf(browser, WEB, server);
  await items(page).first().locator('.inbox-open').click();
  await items(page).first().getByRole('link', { name: 'Open' }).click();
  await expect(page).toHaveURL(/#\/page\.sessions\?id=s2$/);

  await page.goto(url(WEB, SESSIONS, 'web-1'));
  await expect(items(page)).toHaveCount(2);
  server.rows[1].lost = true;
  await items(page).nth(1).locator('.inbox-open').click();
  await expect(page.locator('[data-node="inbox"]').getByRole('alert')).toHaveText('This record no longer exists.');
  await expect(items(page), 'and it leaves the list').toHaveCount(1);
});

test('(inbox live) a mark that never reached the server says so, and works once the network is back', async ({ browser }) => {
  const server: Server = { rows: [{ id: 'm1', record_id: 's1', at: '2026-12-01T08:00:00Z', read: false }], reads: 0, until: [] };
  const page = await browserOf(browser, WEB, server);
  await expect(items(page)).toHaveCount(1);
  const said = page.locator('[data-node="inbox"]').getByRole('alert');
  const all = page.getByRole('button', { name: 'Mark all as read' });

  await page.route(/\/v1\/inbox\/(read-all|[^/]+\/read)$/, (r) => r.abort());
  await all.click();
  await expect(said, 'the reader is told').toHaveText('The server cannot be reached. Try again.');
  await expect(all, 'and can try again').toBeEnabled();
  await items(page).first().locator('.inbox-open').click();
  await expect(said, 'one message too').toHaveText('The server cannot be reached. Try again.');

  await page.unroute(/\/v1\/inbox\/(read-all|[^/]+\/read)$/);
  await all.click();
  await expect(count(page)).toHaveCount(0);
  await expect(said, 'the notice goes').toHaveCount(0);
  expect(server.until).toEqual(['2026-12-01T08:00:00Z']);
});

test('(inbox live) older messages show step by step under their day, and stay when a new one comes', async ({ browser }) => {
  const today = new Date();
  const rows = Array.from({ length: 12 }, (_, i): Row => ({ id: `o${12 - i}`, record_id: 's1', at: new Date(Date.UTC(2025, 0, 12 - i, 8)).toISOString(), read: true }));
  const server: Server = { rows, reads: 0, until: [], cap: 6, asked: [] };
  const page = await browserOf(browser, WEB, server);
  const older = page.getByRole('button', { name: 'Show older messages' });
  await expect(items(page), 'the block shows five at first').toHaveCount(5);
  await expect(page.getByRole('heading', { name: 'Older' })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Today' })).toHaveCount(0);
  await older.click();
  await expect(items(page)).toHaveCount(10);
  expect(server.asked, 'asked from the last one read, once').toEqual(['o7']);
  server.rows.unshift({ id: 'new', record_id: 's2', at: today.toISOString(), read: false });
  await expect(page.getByRole('list', { name: 'Today' }).locator('.inbox-item'), 'a new one stands under today').toHaveCount(1);
  await expect(page.getByRole('list', { name: 'Older' }).locator('.inbox-item'), 'and the older ones stay').toHaveCount(9);
  await older.click();
  await expect(items(page)).toHaveCount(13);
  await expect(older, 'nothing older is left').toHaveCount(0);
});
