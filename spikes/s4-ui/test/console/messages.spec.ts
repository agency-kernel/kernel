import { expect, test } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const MESSAGES = `#/agency/${T1}/messages`;
const draft = (page: import('@playwright/test').Page) =>
  page.evaluate(() => JSON.parse(sessionStorage.getItem('console.draft.00000000-0000-4000-8000-00000000a001') ?? '{}'));

test('template list with Edited / Standard tags; the tenant text of a channel and language', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  const list = page.getByRole('navigation', { name: 'Templates' });
  await expect(list.getByRole('button')).toHaveCount(8);
  await expect(list.locator('[data-template="message.occurrence.reminder"]')).toContainText('Edited');
  await expect(list.locator('[data-template="message.occurrence.moved"]')).toContainText('Standard');
  await list.locator('[data-template="message.occurrence.reminder"]').click();
  await page.getByRole('group', { name: 'Channel' }).getByRole('button', { name: 'SMS' }).click();
  const text = page.getByRole('textbox', { name: 'Text' });
  await expect(text).toHaveValue('Hi! {title} starts at {starts_at}. Reply STOP to opt out.');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  await expect(text).toHaveValue('Rappel : {title} commence à {starts_at}');
});

test('preview with sample data, SMS count, variable chips insert, unknown variables refused', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  await page.locator('[data-template="message.occurrence.moved"]').click();
  await page.getByRole('group', { name: 'Channel' }).getByRole('button', { name: 'SMS' }).click();
  const text = page.getByRole('textbox', { name: 'Text' });
  await text.fill('Moved: ');
  await page.getByRole('button', { name: '{title}' }).click();
  await expect(text).toHaveValue('Moved: {title}');
  await expect(page.getByTestId('message-preview')).toHaveText('Moved: Maths · Year 9 group');
  // a non-GSM character switches the SMS to 70 characters a part
  await expect(page.getByTestId('counter')).toHaveText('27 / 70 characters · 1 SMS');
  await text.fill('x'.repeat(161));
  await expect(page.getByTestId('counter')).toHaveText('161 / 160 characters · 2 SMS');
  await text.fill('See you at {nope}');
  await expect(page.getByRole('alert')).toContainText('Unknown variable: {nope}');
  expect((await draft(page))['message:message.occurrence.moved:sms:en']).toBe('x'.repeat(161));
  await expect(page.locator('[data-template="message.occurrence.moved"]')).toContainText('Not live yet');
});

test('reset to the standard wording; the test send says it is not connected', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  await page.locator('[data-template="message.occurrence.reminder"]').click();
  await page.getByRole('group', { name: 'Channel' }).getByRole('button', { name: 'SMS' }).click();
  await page.getByRole('button', { name: 'Reset EN to the standard wording' }).click();
  await expect(page.getByRole('textbox', { name: 'Text' })).toHaveValue('Reminder: {title} starts at {starts_at}');
  expect((await draft(page))['message:message.occurrence.reminder:sms:en']).toBeNull();
  await expect(page.getByRole('button', { name: 'Send test to the 2 test recipients' })).toBeDisabled();
  await expect(page.getByText('Test sends wait for POST /v1/config/messages/test')).toBeVisible();
  await expect(page.getByText('Quiet hours 20:00 – 08:00 apply to this channel')).toBeVisible();
});

test('product build: messages not connected', async ({ page }) => {
  await open(page, LIVE, MESSAGES, 1280);
  await expect(page.locator('[data-state="not-connected"]')).toContainText('GET /v1/config/messages');
  await expect(page.getByRole('textbox')).toHaveCount(0);
});

for (const width of WIDTHS)
  test(`messages at ${width} px: no sideways scroll`, async ({ page }) => {
    await open(page, FIXTURES, MESSAGES, width);
    await expect(page.getByRole('textbox', { name: 'Text' })).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
  });
