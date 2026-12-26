// The learning content button on the learners page's detail (ADR 043): shown while `GET .../learning-content/offered`
// answers, and the link, which lives a minute, asked for at the click and never before. Records API mocked with
// page.route, the provider's page too.
import { test, expect, type Page, type Route } from '@playwright/test';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';

const ROW = { id: 'l1', first_name: 'Ada', last_name: 'Example', status: 'active', mode: 'remote', version: 1, _can: { edit: true } };
type Answer = { status: number; body: unknown };
const REFUSED: Answer = { status: 403, body: { code: 'content.not_allowed', params: {} } };

async function mockApi(page: Page, offered: Answer, link: Answer) {
  const asked: string[] = [];
  const json = (route: Route, a: Answer) => route.fulfill({ status: a.status, contentType: 'application/json', body: JSON.stringify(a.body) });
  await page.context().route('**/test/content/**', (route) => route.fulfill({ status: 200, contentType: 'text/html', body: '<!doctype html><title>Content</title><h1>Page of the class</h1>' }));
  await page.route('**/v1/**', async (route) => {
    const [, kind, entity, id, last] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'individuals' && id === 'learning-content') {
      asked.push(last ?? 'link');
      return json(route, last ? offered : link);
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, { status: 200, body: meta(entity) }) : json(route, { status: 404, body: {} });
    if (kind === 'views') return json(route, { status: 200, body: { items: [] } });
    if (kind === 'records' && id === 'count') return json(route, { status: 200, body: { total: 0, by: {} } });
    if (kind === 'records' && id) return json(route, { status: 200, body: ROW });
    return json(route, { status: 200, body: { items: [], total: 0, can: {} } });
  });
  return asked;
}
const button = (page: Page) => page.getByRole('button', { name: 'Learning content' });
const open = (page: Page) => signIn(page, 't').then(() => page.goto(`${WEB}/?tenant=oakridge-tutoring&roles=coordinator&client=web-1&locale=en#/page.learners?id=l1`));

test('the link is asked for at the click, each time, and opens the page in a new tab', async ({ page }) => {
  const asked = await mockApi(page, { status: 200, body: {} }, { status: 200, body: { url: '/test/content/t?page=p', expires_at: '2026-12-01T15:15:00Z' } });
  await open(page);
  await expect(button(page)).toBeVisible();
  expect(new Set(asked), 'THE LINK IS ASKED FOR BEFORE THE CLICK').toEqual(new Set(['offered']));
  for (let n = 1; n <= 2; n++) {
    const [tab] = await Promise.all([page.context().waitForEvent('page'), button(page).click()]);
    await expect(tab.getByRole('heading', { name: 'Page of the class' })).toBeVisible();
    expect(await tab.evaluate(() => window.opener), 'the page can reach the app that opened it').toBeNull();
    expect(asked.filter((a) => a === 'link')).toHaveLength(n);
  }
});

test('no button for whom the server offers nothing', async ({ page }) => {
  const asked = await mockApi(page, REFUSED, REFUSED);
  await open(page);
  await expect(page.getByText('Ada').first()).toBeVisible();
  await expect.poll(() => asked.length).toBeGreaterThan(0);
  await expect(button(page), 'A BUTTON WITHOUT THE RIGHT').toHaveCount(0);
});

for (const [name, link, says] of [
  ['refused at the click', { status: 409, body: { code: 'content.no_page', params: { class: 'X' } } }, 'No page is set for the class X'],
  ['to a host the tenant does not list', { status: 200, body: { url: 'https://elsewhere.example.test/p' } }, 'This cannot be shown right now.'],
] as [string, Answer, string][])
  test(`a link ${name} opens nothing and says so`, async ({ page }) => {
    await mockApi(page, { status: 200, body: {} }, link);
    await open(page);
    await button(page).click();
    await expect(page.getByRole('alert').filter({ hasText: says }), 'A LINK THAT IS NOT ALLOWED OPENED').toBeVisible();
    await expect.poll(() => page.context().pages().length, { message: 'a tab stays open' }).toBe(1);
  });
