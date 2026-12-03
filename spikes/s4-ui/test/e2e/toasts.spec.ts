// The shell's toast stack (lane KB item 1): a command result is a polite success toast that closes itself after
// 5 s (not while pointed at or focused); a refusal is an assertive toast that stays until closed; every result is its
// own toast, the same text twice included; a toast never takes focus, and closing one from the keyboard keeps focus
// in the page; StrictMode adds none twice. How many are shown at once (three) is pushToast's, unit-tested in
// test/unit/toasts.test.ts. Time is frozen (only runFor moves it), so no timer fires on its own while a test checks.
import { expect, test, type Page } from '@playwright/test';
import { DEV, noErrors, open, url, WEB } from './util.ts';

const VISIT = { tenant: 'northwind-care', roles: 'carer', route: 'page.visit', args: 'id=v2' };

/** Serve the tenant's mock data with the carer no longer allowed to report an incident: the header's quick action
 * (compiled while it was allowed) is refused when run. */
async function refuseIncident(page: Page, base: string) {
  await page.route(`${base}/data/northwind-care.json`, async (route) => {
    const data = await (await route.fetch()).json();
    data.cedar.roles.carer.commands = data.cedar.roles.carer.commands.filter((c: string) => c !== 'incident.report');
    await route.fulfill({ json: data });
  });
}

/** Open the visit page with the page clock installed, then frozen: from here only `page.clock.runFor` moves time. */
async function openFrozen(page: Page, base: string, locale = 'en') {
  await page.clock.install();
  await page.setViewportSize({ width: 1000, height: 900 });
  noErrors(await open(page, url(base, VISIT, 'web-1', locale), false));
  const now = await page.evaluate(() => Date.now());
  await page.clock.pauseAt(now + 1000);
}

const stack = (page: Page) => page.locator('.toasts .toast');
const focusedText = (page: Page) => page.evaluate(() => (document.activeElement as HTMLElement | null)?.getAttribute('aria-label') ?? document.activeElement?.textContent ?? '');

for (const [kind, base] of [['preview', WEB], ['dev (StrictMode)', DEV]] as const) {
  test(`(toasts) ${kind}: a success is polite and closes itself after 5 s`, async ({ page }) => {
    await openFrozen(page, base);
    await expect(page.locator('.toasts')).toHaveAttribute('aria-live', 'polite'); // mounted before any toast
    await expect(stack(page)).toHaveCount(0);
    await page.getByRole('button', { name: 'Complete visit' }).click();
    await expect(stack(page)).toHaveCount(1);
    const toast = stack(page).first();
    await expect(toast).toHaveAttribute('role', 'status');
    await expect(toast).toHaveAttribute('data-tone', 'success');
    await expect(toast).toHaveText(/Done/);
    await page.clock.runFor(4900);
    await expect(stack(page)).toHaveCount(1);
    await page.clock.runFor(200);
    await expect(stack(page)).toHaveCount(0);
  });

  test(`(toasts) ${kind}: the same result twice gives two toasts, also after the first closed`, async ({ page }) => {
    await openFrozen(page, base);
    const run = page.getByRole('button', { name: 'Complete visit' });
    await run.click();
    await run.click();
    await expect(stack(page)).toHaveCount(2);
    await page.clock.runFor(5100);
    await expect(stack(page)).toHaveCount(0);
    await run.click();
    await expect(stack(page)).toHaveCount(1);
  });
}

test('(toasts) a refusal is assertive and stays past 5 s; a later success closes alone; close removes the refusal', async ({ page }) => {
  await refuseIncident(page, WEB);
  await openFrozen(page, WEB);
  await page.getByRole('button', { name: 'Report an incident' }).click();
  const refusal = stack(page).first();
  await expect(refusal).toHaveAttribute('role', 'alert');
  await expect(refusal).toHaveAttribute('data-tone', 'danger');
  await expect(refusal).toContainText('You cannot do this (incident.report).');
  await page.getByRole('button', { name: 'Report an incident' }).click(); // the same refusal again: its own toast
  await expect(stack(page)).toHaveCount(2);
  await page.getByRole('button', { name: 'Complete visit' }).click();
  await expect(stack(page)).toHaveCount(3);
  await expect(stack(page).nth(2)).toHaveAttribute('data-tone', 'success');
  await page.clock.runFor(30_000);
  await expect(stack(page)).toHaveCount(2);
  await expect(stack(page).nth(0)).toHaveAttribute('data-tone', 'danger');
  await refusal.getByRole('button', { name: 'Close' }).click();
  await expect(stack(page)).toHaveCount(1);
});

test('(toasts) pointing at a success keeps it open', async ({ page }) => {
  await openFrozen(page, WEB);
  await page.getByRole('button', { name: 'Complete visit' }).click();
  await stack(page).first().hover();
  await page.clock.runFor(10_000);
  await expect(stack(page)).toHaveCount(1);
  await page.mouse.move(0, 0);
  await page.clock.runFor(5_100);
  await expect(stack(page)).toHaveCount(0);
});

test('(toasts) a toast never takes focus; focusing it pauses it; Enter on close removes it and focus stays in the page', async ({ page }) => {
  await openFrozen(page, WEB);
  const run = page.getByRole('button', { name: 'Complete visit' });
  await run.focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('Enter');
  await expect(stack(page)).toHaveCount(2);
  expect(await focusedText(page), 'focus stays on the button that ran the command').toBe('Complete visit');
  // keyboard focus on the first toast's close button pauses it (the pointer is elsewhere)
  await page.mouse.move(0, 0);
  await stack(page).nth(0).getByRole('button', { name: 'Close' }).focus();
  await page.clock.runFor(10_000);
  await expect(stack(page)).toHaveCount(1, { timeout: 2000 }); // the unfocused one closed, the focused one stayed
  // the stack is now that one toast: Enter closes it and focus returns to where it came from
  await page.keyboard.press('Enter');
  await expect(stack(page)).toHaveCount(0);
  expect(await focusedText(page)).toBe('Complete visit');
  expect(await page.evaluate(() => document.activeElement === document.body)).toBe(false);
});

test('(toasts) older toasts timing out leave focus and the pause of the focused newest toast alone', async ({ page }) => {
  await openFrozen(page, WEB);
  const run = page.getByRole('button', { name: 'Complete visit' });
  await run.click();
  await run.click();
  await run.click();
  await expect(stack(page)).toHaveCount(3);
  await page.mouse.move(0, 0);
  const newest = await stack(page).nth(2).getAttribute('data-toast');
  await stack(page).nth(2).getByRole('button', { name: 'Close' }).focus();
  await page.clock.runFor(5_100);
  await expect(stack(page)).toHaveCount(1); // the two older ones closed on their timers
  const at = () => page.evaluate(() => document.activeElement?.closest('.toast')?.getAttribute('data-toast') ?? null);
  expect(await at(), 'a timer close never moves focus').toBe(newest);
  await page.clock.runFor(15_100);
  await expect(stack(page)).toHaveCount(1); // still focused, still paused
  expect(await at()).toBe(newest);
});

test('(toasts) closing a focused toast from the keyboard moves focus to the next toast', async ({ page }) => {
  await refuseIncident(page, WEB);
  await openFrozen(page, WEB);
  const run = page.getByRole('button', { name: 'Report an incident' });
  await run.click();
  await run.click();
  await expect(stack(page)).toHaveCount(2);
  await stack(page).nth(0).getByRole('button', { name: 'Close' }).focus();
  await page.keyboard.press('Enter');
  await expect(stack(page)).toHaveCount(1);
  const next = await page.evaluate(() => document.activeElement?.closest('.toast')?.getAttribute('data-toast'));
  expect(next).toBe(await stack(page).first().getAttribute('data-toast'));
});

test('(toasts) French close label', async ({ page }) => {
  await refuseIncident(page, WEB);
  await openFrozen(page, WEB, 'fr');
  await page.getByRole('button', { name: 'Signaler un incident' }).click();
  await expect(stack(page).first().getByRole('button', { name: 'Fermer' })).toBeVisible();
});
