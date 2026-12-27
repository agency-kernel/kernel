// The popup preview (bo-popup-builder): the open popup drawn as the app draws it, with the app's stylesheet and the
// popup block's own buttons, in a frame of a phone's or a computer's width. The product build against mocked endpoints.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { LIVE, noSidewaysScroll, open } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const read = (f: string) => JSON.parse(readFileSync(new URL(`../../console/fixtures/${f}.json`, import.meta.url), 'utf8'));

async function show(page: Page, change: (p: Record<string, unknown>) => void = () => {}, width = 1280) {
  const docs = read('popups');
  change(docs.draft.popups[0]);
  docs.live = structuredClone(docs.draft);
  await page.route('**/v1/settings/access**', (r) => r.fulfill({ json: read('settings-access') }));
  await page.route('**/v1/popups**', (r) => r.fulfill({ json: docs }));
  await open(page, LIVE, `#/agency/${T1}/popups`, width);
  return page.locator('[data-preview]');
}
const inFrame = (page: Page) => page.frameLocator('[data-testid="popup-preview"]');
/** The preview's buttons, in order (polled: the frame draws after the page). */
const buttons = (page: Page) => inFrame(page).locator('[data-popup-action], .popup-sign-out').allTextContents();

test('the preview draws the open popup with its words, and follows what is typed', async ({ page }) => {
  await show(page);
  const f = inFrame(page);
  await expect(f.getByRole('dialog', { name: 'Welcome back' })).toBeVisible();
  await expect(f.locator('.popup-text')).toHaveText('The new term starts on Monday. Please check your sessions.');
  await page.locator('[data-section="popup"] [data-lang="en"]').getByLabel('Title').fill('Hello again');
  await expect(f.getByRole('dialog', { name: 'Hello again' }), 'THE PREVIEW DOES NOT FOLLOW THE TYPING').toBeVisible();
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'In French' }).click();
  await expect(f.getByRole('dialog', { name: 'Bon retour' })).toBeVisible();
  await expect.poll(() => buttons(page)).toEqual(['J’ai lu', 'Fermer']);
});

test('the buttons are the app’s own: a close it adds, a later when it may be put off, only sign out beside a blocking one', async ({ page }) => {
  await show(page, (p) => (p.snooze = { hours: 24, max: 3 }));
  await expect.poll(() => buttons(page)).toEqual(['I have read it', 'Remind me later', 'Close']);
  await page.getByLabel('People must answer before they go on').check();
  await expect(inFrame(page).locator('.popup-sign-out')).toHaveText('Sign out');
  await expect.poll(() => buttons(page), 'A BLOCKING POPUP OFFERS A WAY AROUND IT').toEqual(['Sign out', 'I have read it']);
});

test('the shape is the app’s: a panel sits at the bottom of the frame, a strip is a banner', async ({ page }) => {
  await show(page, (p) => (p.as = 'sheet'));
  const sheet = inFrame(page).locator('.popup-sheet');
  await expect(sheet).toBeVisible();
  const { bottom, height } = await sheet.evaluate((e) => ({ bottom: e.getBoundingClientRect().bottom, height: e.ownerDocument.documentElement.clientHeight }));
  expect(Math.round(bottom), 'THE PANEL IS NOT AT THE BOTTOM').toBe(height);
  await page.getByLabel('How it opens').selectOption('banner');
  await expect(inFrame(page).locator('.popup-banner strong')).toHaveText('Welcome back');
  await expect(inFrame(page).getByRole('dialog')).toHaveCount(0);
});

/** The frame's own screen width, and whether all of it lies inside the card's box. */
const fits = (page: Page) =>
  page.getByTestId('popup-preview').evaluate((f: HTMLIFrameElement) => {
    const b = f.parentElement!.getBoundingClientRect(), r = f.getBoundingClientRect();
    return { screen: f.contentWindow!.innerWidth, inside: r.left >= b.left - 0.5 && r.right <= b.right + 0.5 && r.bottom <= b.bottom + 0.5 };
  });

for (const width of [390, 1280])
  test(`at ${width} px the frame keeps a phone's or a computer's screen, scaled to fit, never cut`, async ({ page }) => {
    const preview = await show(page, () => {}, width);
    await expect.poll(() => fits(page)).toEqual({ screen: 390, inside: true });
    await preview.getByRole('button', { name: 'On a computer' }).click();
    await expect.poll(() => fits(page), 'THE COMPUTER SCREEN IS CUT').toEqual({ screen: 1024, inside: true });
    expect(await noSidewaysScroll(page), 'THE WIDE FRAME WIDENS THE PAGE').toBe(true);
  });

test('a language with no words of its own shows English, as the server sends it', async ({ page }) => {
  const preview = await show(page);
  const f = inFrame(page);
  // emptied, a French text is taken out of the draft (bo-popup-builder `write`)
  const fr = page.locator('[data-section="popup"] [data-lang="fr"]');
  await fr.getByLabel('Title').fill('');
  await fr.getByLabel('Words on the button').fill('');
  await preview.getByRole('button', { name: 'In French' }).click();
  await expect(f.getByRole('dialog', { name: 'Welcome back' }), 'AN EMPTY LANGUAGE IS DRAWN EMPTY').toBeVisible();
  await expect.poll(() => buttons(page)).toEqual(['I have read it', 'Fermer']);
});

test('the app’s stylesheet and the platform’s colours are drawn: the main button has the brand colour', async ({ page }) => {
  await show(page);
  const look = await inFrame(page).locator('.btn.primary').evaluate((b) => {
    const doc = b.ownerDocument;
    const brand = getComputedStyle(doc.documentElement).getPropertyValue('--color-brand-primary').trim();
    // the brand colour as the browser writes it, to compare with the button's
    const probe = doc.createElement('i');
    probe.style.color = brand;
    doc.body.append(probe);
    const want = getComputedStyle(probe).color;
    probe.remove();
    return { brand, bg: getComputedStyle(b).backgroundColor, want };
  });
  expect(look.brand, 'NO PLATFORM COLOURS IN THE FRAME').not.toBe('');
  expect(look.bg, 'THE APP STYLESHEET IS NOT DRAWN').toBe(look.want);
});

test('a banner spans the page as in the app, and another popup opens the preview afresh', async ({ page }) => {
  // a short title and no text: the banner's width is then the page's, never its words'
  const preview = await show(page, (p) => ((p.as = 'banner'), delete p.text));
  await page.locator('[data-section="popup"] [data-lang="en"]').getByLabel('Title').fill('Hi');
  await expect(inFrame(page).locator('.popup-banner strong')).toHaveText('Hi');
  const span = await inFrame(page).locator('.popup-banner').evaluate((b) => ({ w: b.getBoundingClientRect().width, room: b.ownerDocument.documentElement.clientWidth }));
  // the app's `.body` holds its banners: the page's width less its 16px padding on each side
  expect(Math.abs(span.w - (span.room - 2 * 16)), 'THE BANNER IS NOT PLACED AS IN THE APP').toBeLessThan(1);
  await preview.getByRole('button', { name: 'On a computer' }).click();
  await page.getByRole('button', { name: 'Add a popup' }).click();
  await expect(page.locator('[data-preview]').getByRole('button', { name: 'On a phone' })).toHaveAttribute('aria-pressed', 'true');
});

test('the page behind a dialog is darkened as in the app; a banner leaves it as it is', async ({ page }) => {
  await show(page);
  const scrim = await inFrame(page).locator('.popup-scrim').evaluate((e) => {
    const r = e.getBoundingClientRect(), st = getComputedStyle(e);
    return { w: r.width, h: r.height, screen: [innerWidth, innerHeight], bg: st.backgroundColor };
  });
  expect([scrim.w, scrim.h], 'THE PAGE BEHIND IS NOT DARKENED').toEqual(scrim.screen);
  expect(scrim.bg).not.toBe('rgba(0, 0, 0, 0)');
  await page.getByLabel('How it opens').selectOption('banner');
  await expect(inFrame(page).locator('.popup-scrim')).toHaveCount(0);
});

test('a button whose words are still missing reads “…”, not the app’s Close', async ({ page }) => {
  await show(page);
  for (const l of ['en', 'fr']) await page.locator(`[data-section="popup"] [data-lang="${l}"]`).getByLabel('Words on the button').fill('');
  await expect.poll(() => buttons(page), 'A BUTTON WITHOUT WORDS READS AS CLOSE').toEqual(['…', 'Close']);
});
