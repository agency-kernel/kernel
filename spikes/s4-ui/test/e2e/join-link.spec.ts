// A session's join action (G11) on the sessions page's detail: the link is the server's answer to `GET
// /v1/occurrences/{id}/join` (crates/mod-occurrences/src/join.rs), offered only when it answers and only on a URL whose
// host the tenant lists (`link_hosts`); records API mocked with page.route, the video provider's room too.
import { test, expect, type Page, type Route } from '@playwright/test';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';

const ROW = { id: 'o1', title: 'Algebra', starts_at: '2026-12-01T14:00:00Z', ends_at: '2026-12-01T15:00:00Z', status: 'scheduled', delivery_mode: 'remote', kind: 'tutorial', time_zone: 'Europe/London', version: 1, _can: { edit: true, cancel: true, move: true } };
const ROOM = 'https://video.example.test/room-o1';

type Join = { status: number; body: unknown };
/** The records API, with the join route answering `join`; every join asked is counted. */
async function mockApi(page: Page, join: Join) {
  const asked: string[] = [];
  const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  await page.context().route('https://video.example.test/**', (route) =>
    route.fulfill({ status: 200, contentType: 'text/html', body: '<!doctype html><title>Video room</title><h1>Fake video room</h1>' }),
  );
  await page.route('**/v1/**', async (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'occurrences' && id === 'join') {
      asked.push(`${req.method()} ${u.pathname} ${req.postData() ?? ''}`.trim());
      return json(route, join.status, join.body);
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'history') return json(route, 200, { items: [], truncated: false });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && id) return id === 'o1' ? json(route, 200, ROW) : json(route, 404, { code: 'record.not_found' });
    if (kind === 'records' && entity === 'occurrence') return json(route, 200, { items: [ROW], total: 1, can: { create: false } });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return asked;
}

const open = (page: Page, role = 'tutor') =>
  signIn(page, 't').then(() => page.goto(`${WEB}/?tenant=oakridge-tutoring&roles=${role}&client=web-1&locale=en#/page.sessions?id=o1`));
const detail = (page: Page) => page.getByRole('dialog', { name: 'Session' });
const joinLink = (page: Page) => page.getByRole('link', { name: 'Join the session' });
/** The join action once the route answered and nothing was offered. */
const noLink = (page: Page) => detail(page).locator('[data-link-from="occurrences.join"][data-link-state="none"]');

test('a participant inside the window gets the room link and lands in the room', async ({ page }) => {
  const asked = await mockApi(page, { status: 200, body: { join_url: ROOM, closes_at: '2026-12-01T15:15:00Z' } });
  await open(page);
  await expect(detail(page).getByText('Algebra').first()).toBeVisible();
  await expect(joinLink(page), 'the participant gets no room link').toHaveAttribute('href', ROOM);
  expect(asked).toEqual(['GET /v1/occurrences/o1/join']);
  await expect(noLink(page)).toHaveCount(0);
  const [room] = await Promise.all([page.context().waitForEvent('page'), joinLink(page).click()]);
  await room.waitForLoadState();
  expect(room.url()).toBe(ROOM);
  await expect(room.getByRole('heading', { name: 'Fake video room' })).toBeVisible();
});

test('no link for whom the server refuses: not a participant, outside the window, cancelled', async ({ page }) => {
  const asked = await mockApi(page, { status: 404, body: { code: 'record.not_found', params: {} } });
  await open(page, 'coordinator');
  await expect(detail(page).getByText('Algebra').first()).toBeVisible();
  await expect(noLink(page), 'a link is offered on a refusal').toHaveCount(1);
  expect(asked).toEqual(['GET /v1/occurrences/o1/join']);
  await expect(joinLink(page)).toHaveCount(0);
});

for (const url of ['https://elsewhere.example.test/room-o1', 'http://video.example.test/room-o1', 'javascript:alert(1)'])
  test(`no link to a host the tenant does not list, nor over plain http to a remote host: ${url}`, async ({ page }) => {
    const asked = await mockApi(page, { status: 200, body: { join_url: url, closes_at: '2026-12-01T15:15:00Z' } });
    await open(page);
    await expect(detail(page).getByText('Algebra').first()).toBeVisible();
    await expect(noLink(page), `a link to ${url} is offered`).toHaveCount(1);
    expect(asked).toEqual(['GET /v1/occurrences/o1/join']);
    await expect(joinLink(page)).toHaveCount(0);
  });
