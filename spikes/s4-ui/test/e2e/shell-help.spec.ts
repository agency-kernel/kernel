// The shell's help panel (bo-help-content item 3): the footer help item opens it on the web; it shows the help text of
// the person's own role, the agency's phone and its help page, and closes with Escape or its close button. A client
// without the panel (native) keeps the item's link (tests/e2e/shell-footer.spec.ts).
import { expect, test, type Page } from '@playwright/test';
import { noErrors, open, url, WEB } from './util.ts';

const COORD = { tenant: 'northwind-care', roles: 'coordinator', route: 'page.team' };
const CARER = { tenant: 'northwind-care', roles: 'carer', route: 'page.round' };
const nav = (page: Page) => page.getByRole('navigation');
const panel = (page: Page) => page.getByRole('dialog', { name: 'Help' });

test('(help) web: the footer item opens the panel with my own text, the phone and the help page', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  const item = nav(page).getByRole('link', { name: 'Help' });
  await expect(item).toHaveAttribute('aria-haspopup', 'dialog');
  await item.click();
  await expect(panel(page), 'web help: the footer help item opens the help panel').toBeVisible();
  await expect(panel(page)).toContainText('Questions about rounds and the team?');
  await expect(panel(page)).not.toContainText('A problem on a visit?');
  await expect(panel(page).getByRole('link', { name: '+44 20 7946 0000' })).toHaveAttribute('href', 'tel:+442079460000');
  await expect(panel(page).getByRole('link', { name: 'Open the help page' })).toHaveAttribute('href', 'https://help.northwind.example/carers');
  await page.keyboard.press('Escape');
  await expect(panel(page)).toHaveCount(0);
  // the address did not change: the panel is no page
  expect(page.url()).toContain('page.team');
});

test('(help) web phone: under "more", a carer reads the carer text only; the close button closes it', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  noErrors(await open(page, url(WEB, CARER, 'web-1'), false));
  await nav(page).getByRole('button', { name: /More/ }).click();
  await nav(page).getByRole('link', { name: /Help/ }).click();
  await expect(panel(page)).toContainText('A problem on a visit? Call the office, day or night.');
  await expect(panel(page)).not.toContainText('Questions about rounds');
  const box = await panel(page).boundingBox();
  expect(box!.width).toBeLessThanOrEqual(360);
  await panel(page).getByRole('button', { name: 'Close' }).click();
  await expect(panel(page)).toHaveCount(0);
});

test('(help) web keyboard: Tab stays in the panel, Escape closes it from anywhere inside, focus goes back to the item', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  const item = nav(page).getByRole('link', { name: 'Help' });
  await item.focus();
  await page.keyboard.press('Enter');
  await expect(panel(page)).toBeVisible();
  for (let i = 0; i < 6; i++) {
    await page.keyboard.press('Tab');
    expect(await panel(page).evaluate((d) => d.contains(document.activeElement)), `web help keyboard: Tab ${i + 1} stays in the panel`).toBe(true);
  }
  await page.keyboard.press('Escape');
  await expect(panel(page)).toHaveCount(0);
  await expect(item, 'web help keyboard: focus is back on the help item').toBeFocused();
  // a click on the text, then Escape: still closes
  await item.click();
  await panel(page).getByText('Questions about rounds and the team?').click();
  await page.keyboard.press('Escape');
  await expect(panel(page), 'web help keyboard: Escape closes after a click inside').toHaveCount(0);
});

test('(help) web: a modified click is left to the browser (a new tab on the help page), no panel', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  // after the app's own handler: note whether it kept the link's default, then stop the tab (no outside host here)
  await page.evaluate(() =>
    document.addEventListener('click', (e) => {
      (window as unknown as { kept: boolean }).kept = !e.defaultPrevented;
      e.preventDefault();
    }),
  );
  await nav(page).getByRole('link', { name: 'Help' }).click({ modifiers: ['ControlOrMeta'] });
  expect(await page.evaluate(() => (window as unknown as { kept: boolean }).kept), 'web help: a modified click follows the link').toBe(true);
  await expect(panel(page)).toHaveCount(0);
  await nav(page).getByRole('link', { name: 'Help' }).click();
  expect(await page.evaluate(() => (window as unknown as { kept: boolean }).kept), 'a plain click opens the panel instead').toBe(false);
  await expect(panel(page)).toBeVisible();
});

test('(help chat) web: where the agency offers it, the panel asks the help assistant and keeps the conversation', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  await nav(page).getByRole('link', { name: 'Help' }).click();
  const chat = panel(page).getByRole('region', { name: 'Ask the help assistant' });
  await expect(chat, 'THE HELP CHAT NOT OFFERED').toBeVisible();
  await expect(chat, 'THE NOTE TO LEAVE NAMES OUT NOT SHOWN').toContainText("Do not write a pupil's name");
  const box = chat.getByLabel('Your question');
  const ask = chat.getByRole('button', { name: 'Ask' });
  await expect(ask, 'nothing to ask yet').toBeDisabled();
  await box.fill('How do I move a visit?');
  await ask.click();
  const said = chat.getByRole('listitem');
  await expect(said, 'THE QUESTION AND ITS ANSWER NOT SHOWN').toHaveCount(2);
  await expect(said.nth(0)).toContainText('You: How do I move a visit?');
  await expect(said.nth(1)).toContainText('Assistant: This is a simulated answer to 1 message. Nothing was sent.');
  await expect(box, 'the box is empty for the next question').toHaveValue('');
  await box.fill('And cancel one?');
  await box.press('Enter');
  await expect(box).toHaveValue('And cancel one?\n');
  await ask.click();
  await expect(said, 'THE CONVERSATION NOT KEPT WHILE THE PANEL IS OPEN').toHaveCount(4);
  await expect(said.nth(2)).toContainText('You: And cancel one?');
  await expect(said.nth(3), 'THE WHOLE CONVERSATION NOT SENT WITH THE QUESTION').toContainText('a simulated answer to 3 messages');
  // closed, the conversation is gone: nothing keeps it
  await page.keyboard.press('Escape');
  await nav(page).getByRole('link', { name: 'Help' }).click();
  await expect(panel(page).getByRole('region', { name: 'Ask the help assistant' }).getByRole('listitem'), 'THE CONVERSATION KEPT AFTER CLOSING').toHaveCount(0);
});

test('(help chat) web: a refused question says why and stays in the box to be asked again', async ({ page }) => {
  await page.clock.install();
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  await nav(page).getByRole('link', { name: 'Help' }).click();
  const chat = panel(page).getByRole('region', { name: 'Ask the help assistant' });
  const long = 'How do I move a visit? '.repeat(800);
  await chat.getByLabel('Your question').fill(long);
  // the clock held while the assistant answers: whatever is typed meanwhile must not be lost to the refused question
  await page.clock.pauseAt(Date.now() + 60_000);
  await chat.getByRole('button', { name: 'Ask' }).click();
  await expect(chat.getByRole('status')).toBeVisible();
  await expect(chat.getByLabel('Your question'), 'THE BOX TAKES TYPING WHILE THE ASSISTANT ANSWERS').toHaveJSProperty('readOnly', true);
  await page.clock.resume();
  await expect(chat.getByRole('alert'), 'A REFUSAL NOT SAID').toHaveText('The question is too long. Shorten it, or close the help to start a new conversation.');
  await expect(chat.getByLabel('Your question'), 'THE REFUSED QUESTION LOST').toHaveValue(long.trim());
  await expect(chat.getByRole('listitem'), 'a refused question is not in the conversation').toHaveCount(0);
  await expect(chat.getByLabel('Your question'), 'FOCUS NOT BACK IN THE BOX').toBeFocused();
  await page.keyboard.press('Escape');
  await expect(panel(page), 'ESCAPE NO LONGER CLOSES THE PANEL AFTER A QUESTION').toHaveCount(0);
});
