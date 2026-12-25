// The Messages page against the real server (GET /v1/config/messages): a text the agency writes goes to the server's
// draft as the one setting `messaging.texts`, and the server's own checks of a text reach the page. Runs after
// agency.spec.ts (one worker, files in order) and leaves no draft behind.
import { expect, test } from '@playwright/test';
import { apiLog, as, seeded } from './seeded.ts';

const api = () => {
  const a = seeded();
  return { authorization: `Bearer ${a.tokens.admin}`, 'x-tenant': a.tenant };
};
const loaded = (page: import('@playwright/test').Page) => expect(page.getByRole('status')).toHaveCount(0, { timeout: 15_000 });

test.afterAll(async ({ request }) => {
  await request.delete('/v1/settings/draft', { headers: api() });
});

test('the admin words a reminder SMS: the server keeps it in its draft as messaging.texts', async ({ page, request }) => {
  const log = apiLog(page);
  await as(page, 'admin', '#/agency/{agency}/messages');
  await loaded(page);
  await page.locator('[data-template="message.occurrence.reminder"]').click();
  await page.getByRole('group', { name: 'Channel' }).getByRole('button', { name: 'SMS' }).click();
  const saved = page.waitForResponse((r) => r.url().endsWith('/v1/settings/draft') && r.request().method() === 'PUT');
  await page.getByRole('textbox', { name: 'Text' }).fill('See you at {starts_at} for {title}');
  expect((await saved).status()).toBe(200);
  const draft = await (await request.get('/v1/settings/draft', { headers: api() })).json();
  expect(draft.draft.changes['messaging.texts']).toEqual({ 'message.occurrence.reminder': { default: { sms: { en: 'See you at {starts_at} for {title}' } } } });
  expect(log).toContain('GET /v1/config/messages 200');
  await expect(page.locator('[data-template="message.occurrence.reminder"]')).toContainText('Not live yet');
});

test('a sign-in code text without its code is refused by the server, the page says why in words, and a fixed text saves', async ({ page }) => {
  await as(page, 'admin', '#/agency/{agency}/messages');
  await loaded(page);
  await page.locator('[data-template="message.identity.code"]').click();
  const saved = page.waitForResponse((r) => r.url().endsWith('/v1/settings/draft') && r.request().method() === 'PUT');
  await page.getByRole('textbox', { name: 'Text' }).fill('Welcome!');
  expect((await saved).status()).toBe(422);
  await expect(page.locator('[data-state="refused"]')).toHaveText('Not saved: this message must show {code}, so every text of it keeps {code}. Your earlier changes are kept.');
  // the server's draft is the one before: the earlier text is still in it, the refused one is not
  await expect(page.locator('[data-template="message.occurrence.reminder"]')).toContainText('Not live yet');
  // a text with the code again saves, and the words go
  const again = page.waitForResponse((r) => r.url().endsWith('/v1/settings/draft') && r.request().method() === 'PUT');
  await page.getByRole('textbox', { name: 'Text' }).fill('Welcome! Your code is {code}');
  expect((await again).status()).toBe(200);
  await expect(page.locator('[data-state="refused"]')).toHaveCount(0);
});
