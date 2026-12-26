import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const MESSAGES = `#/agency/${T1}/messages`;
const draft = (page: import('@playwright/test').Page) =>
  page.evaluate(() => JSON.parse(sessionStorage.getItem('console.draft.00000000-0000-4000-8000-00000000a001') ?? '{}'));

test('each channel the server sends on has its own name and note, push included; its texts are the standard ones', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  const tabs = page.getByRole('group', { name: 'Channel' }).getByRole('button');
  await expect(tabs).toHaveText(['In-app', 'SMS', 'Email', 'Phone notification']);
  await tabs.filter({ hasText: 'Phone notification' }).click();
  await expect(page.getByText('Shown as a notification on the phones where the app may notify')).toBeVisible();
  await expect(page.getByText('Shown in the inbox, two lines at most')).toHaveCount(0);
  // no text of the agency's own: the standard push text is shown to start from
  await expect(page.getByRole('textbox', { name: 'Text' })).toHaveValue('Your tutor has not joined {title} yet; the centre has been told');
});

test('template list with Edited / Standard tags; the tenant text of a channel and language', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  const list = page.getByRole('navigation', { name: 'Templates' });
  await expect(list.getByRole('button')).toHaveCount(8);
  await expect(list.locator('[data-template="message.occurrence.reminder"]')).toContainText('Edited');
  await expect(list.locator('[data-template="message.occurrence.cancelled"]')).toContainText('Standard');
  // a text with a condition of its own (to a guardian) makes the message the agency's too
  await expect(list.locator('[data-template="message.occurrence.moved"]')).toContainText('Edited');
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
  // the draft holds the one setting of every text: the agency's earlier texts kept beside the new one, its text
  // with a condition (to a guardian) of the same template too
  expect((await draft(page))['messaging.texts']).toEqual({
    'message.occurrence.reminder': { default: { sms: { en: 'Hi! {title} starts at {starts_at}. Reply STOP to opt out.' } } },
    'message.occurrence.moved': { for_guardian: { sms: { en: "Your child's {title} now starts at {starts_at}" } }, default: { sms: { en: 'x'.repeat(161) } } },
  });
  await expect(page.locator('[data-template="message.occurrence.moved"]')).toContainText('Not live yet');
});

test('reset to the standard wording; the test send says it is not connected', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  await page.locator('[data-template="message.occurrence.reminder"]').click();
  await page.getByRole('group', { name: 'Channel' }).getByRole('button', { name: 'SMS' }).click();
  await page.getByRole('button', { name: 'Reset EN to the standard wording' }).click();
  await expect(page.getByRole('textbox', { name: 'Text' })).toHaveValue('Reminder: {title} starts at {starts_at}');
  // back to standard is the entry taken out; the agency's other texts stay
  expect((await draft(page))['messaging.texts']).toEqual({ 'message.occurrence.moved': { for_guardian: { sms: { en: "Your child's {title} now starts at {starts_at}" } } } });
  // typing its own text again is no change at all
  await page.getByRole('textbox', { name: 'Text' }).fill('Hi! {title} starts at {starts_at}. Reply STOP to opt out.');
  expect((await draft(page))['messaging.texts']).toBeUndefined();
  await expect(page.getByRole('button', { name: 'Send test to the 2 test recipients' })).toBeDisabled();
  await expect(page.getByText('Test sends wait for POST /v1/config/messages/test')).toBeVisible();
  await expect(page.getByText('Quiet hours 20:00 – 08:00 apply to this channel')).toBeVisible();
});

test('product build: GET /v1/config/messages with X-Tenant; a text goes to the draft as messaging.texts', async ({ page }) => {
  const answer = JSON.parse(readFileSync(new URL('../../console/fixtures/config-messages.json', import.meta.url), 'utf8'));
  const asked: string[] = [];
  const saved: unknown[] = [];
  await page.route('**/v1/config/messages**', (r) => (asked.push(r.request().headers()['x-tenant']), r.fulfill({ json: answer })));
  await page.route('**/v1/settings/draft', (r) => (r.request().method() === 'PUT' ? (saved.push(r.request().postDataJSON()), r.fulfill({ json: {} })) : r.fulfill({ json: { version: 7, draft: null } })));
  await open(page, LIVE, MESSAGES, 1280);
  await page.locator('[data-template="message.occurrence.moved"]').click();
  // a template with a condition's text names how many, edited elsewhere later
  await expect(page.getByRole('note').filter({ hasText: 'Texts with a condition' })).toHaveText('Texts with a condition (such as to a guardian): 1, not edited here yet.');
  await page.getByRole('group', { name: 'Channel' }).getByRole('button', { name: 'SMS' }).click();
  await page.getByRole('textbox', { name: 'Text' }).fill('Moved: {title}');
  await expect.poll(() => saved.at(-1)).toEqual({ base_version: 7, changes: { 'messaging.texts': {
    'message.occurrence.reminder': { default: { sms: { en: 'Hi! {title} starts at {starts_at}. Reply STOP to opt out.' } } },
    'message.occurrence.moved': { for_guardian: { sms: { en: "Your child's {title} now starts at {starts_at}" } }, default: { sms: { en: 'Moved: {title}' } } },
  } } });
  expect(asked[0]).toBe(T1);
});

test('product build: a text the server refuses reads in words, with the variable it needs', async ({ page }) => {
  const answer = JSON.parse(readFileSync(new URL('../../console/fixtures/config-messages.json', import.meta.url), 'utf8'));
  await page.route('**/v1/config/messages**', (r) => r.fulfill({ json: answer }));
  await page.route('**/v1/settings/draft', (r) => (r.request().method() === 'PUT'
    ? r.fulfill({ status: 422, json: { code: 'messaging.text_too_long', params: { at: 'x', max: 300 }, status: 422 } })
    : r.fulfill({ json: { version: 7, draft: null } })));
  await open(page, LIVE, MESSAGES, 1280);
  await page.getByRole('textbox', { name: 'Text' }).fill('Late: {title}');
  await expect(page.locator('[data-state="refused"]')).toHaveText("Not saved: a text is longer than the agency's limit of 300 characters. Your earlier changes are kept.");
});

test('a reset of all the agency\'s texts (Settings: back to inherited) reads as none of its own, and an edit keeps it', async ({ page }) => {
  await page.addInitScript(() => sessionStorage.setItem('console.draft.00000000-0000-4000-8000-00000000a001', JSON.stringify({ 'messaging.texts': null })));
  await open(page, FIXTURES, MESSAGES, 1280);
  const list = page.getByRole('navigation', { name: 'Templates' });
  await expect(list.locator('[data-template="message.occurrence.reminder"]')).toContainText('Not live yet');
  await list.locator('[data-template="message.occurrence.reminder"]').click();
  await page.getByRole('group', { name: 'Channel' }).getByRole('button', { name: 'SMS' }).click();
  await expect(page.getByRole('textbox', { name: 'Text' })).toHaveValue('Reminder: {title} starts at {starts_at}');
  await list.locator('[data-template="message.occurrence.moved"]').click();
  await page.getByRole('textbox', { name: 'Text' }).fill('Moved: {title}');
  // the new text only: none of the reset ones comes back
  expect((await draft(page))['messaging.texts']).toEqual({ 'message.occurrence.moved': { default: { sms: { en: 'Moved: {title}' } } } });
});

test('product build: an unknown refusal says the server refused it, with its code', async ({ page }) => {
  const answer = JSON.parse(readFileSync(new URL('../../console/fixtures/config-messages.json', import.meta.url), 'utf8'));
  await page.route('**/v1/config/messages**', (r) => r.fulfill({ json: answer }));
  await page.route('**/v1/settings/draft', (r) => (r.request().method() === 'PUT'
    ? r.fulfill({ status: 422, json: { code: 'messaging.something_new', params: {}, status: 422 } })
    : r.fulfill({ json: { version: 7, draft: null } })));
  await open(page, LIVE, MESSAGES, 1280);
  await page.getByRole('textbox', { name: 'Text' }).fill('Late: {title}');
  await expect(page.locator('[data-state="refused"]')).toHaveText("Changes can't be saved here: the server refused it (messaging.something_new).");
});

test('product build: a message whose every text has a condition is shown and not editable here', async ({ page }) => {
  const answer = JSON.parse(readFileSync(new URL('../../console/fixtures/config-messages.json', import.meta.url), 'utf8'));
  const only = answer.templates.find((x: { key: string }) => x.key === 'message.occurrence.moved');
  Object.assign(only, { default_variant: null, texts: null });
  await page.route('**/v1/config/messages**', (r) => r.fulfill({ json: answer }));
  await page.route('**/v1/settings/draft', (r) => r.fulfill({ json: { version: 7, draft: null } }));
  await open(page, LIVE, MESSAGES, 1280);
  await page.locator('[data-template="message.occurrence.moved"]').click();
  await expect(page.getByRole('note').filter({ hasText: 'has a condition' })).toHaveText('Each text of this message has a condition: none is edited here yet.');
  await expect(page.getByRole('textbox', { name: 'Text' })).toBeDisabled();
});

for (const width of WIDTHS)
  test(`messages at ${width} px: no sideways scroll`, async ({ page }) => {
    await open(page, FIXTURES, MESSAGES, width);
    await expect(page.getByRole('textbox', { name: 'Text' })).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
  });
