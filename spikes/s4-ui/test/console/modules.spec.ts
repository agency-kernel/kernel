import { expect, test } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const MODULES = `#/agency/${T1}/modules`;

test('one switch per module; turning one off warns the modules that need it', async ({ page }) => {
  await open(page, FIXTURES, MODULES, 1280);
  await expect(page.getByRole('switch')).toHaveCount(4);
  const scheduling = page.getByRole('switch', { name: 'Scheduling' });
  await expect(scheduling).toHaveAttribute('aria-checked', 'true');
  await expect(page.locator('[data-module="matching"] .warn')).toHaveCount(0);
  await scheduling.click();
  await expect(scheduling).toHaveAttribute('aria-checked', 'false');
  await expect(page.locator('[data-module="scheduling"]')).toContainText('Off: screens hidden, automations stopped, data kept.');
  await expect(page.locator('[data-module="matching"] .warn')).toHaveText('Needs Scheduling: it stays hidden until that is on.');
  await expect(page.locator('[data-module="scheduling"]')).toContainText('Not live yet');
  // its automations stop
  await expect(page.locator('[data-automation="evening_reminder"]')).toContainText('Stopped: Scheduling is off');
  // on again: back to the live value, nothing in the draft
  await scheduling.click();
  await expect(page.locator('[data-module="scheduling"]')).not.toContainText('Not live yet');
  expect(await page.evaluate(() => sessionStorage.getItem(`console.draft.00000000-0000-4000-8000-00000000a001`))).toBe('{}');
});

test('automations: On / Test mode / Paused, and a flow paused by the platform is locked', async ({ page }) => {
  await open(page, FIXTURES, MODULES, 1280);
  await expect(page.locator('[data-automation="session_reminder"]')).toContainText('Emergency stop by the platform');
  await expect(page.locator('[data-automation="session_reminder"] button')).toHaveCount(0);
  const nudge = page.getByRole('group', { name: 'Report nudge: state' });
  await expect(nudge.getByRole('button', { name: 'Test mode' })).toHaveAttribute('aria-pressed', 'true');
  const moved = page.getByRole('group', { name: 'Session moved: state' });
  await moved.getByRole('button', { name: 'Paused' }).click();
  await expect(moved.getByRole('button', { name: 'Paused' })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('[data-automation="session_moved"]')).toContainText('Not live yet');
  const draft = JSON.parse((await page.evaluate(() => sessionStorage.getItem(`console.draft.00000000-0000-4000-8000-00000000a001`)))!);
  expect(draft['automations.paused']).toEqual(['session_moved']);
  // the platform-paused flow is never written by the tenant
  expect(draft['automations.paused']).not.toContain('session_reminder');
  await nudge.getByRole('button', { name: 'On' }).click();
  await expect(nudge.getByRole('button', { name: 'On' })).toHaveAttribute('aria-pressed', 'true');
});

test('product build: modules not connected', async ({ page }) => {
  await open(page, LIVE, MODULES, 1280);
  await expect(page.locator('[data-state="not-connected"]')).toContainText('GET /v1/config/modules');
  await expect(page.getByRole('switch')).toHaveCount(0);
});

for (const width of WIDTHS)
  test(`modules at ${width} px: no sideways scroll`, async ({ page }) => {
    await open(page, FIXTURES, MODULES, width);
    await expect(page.getByRole('switch').first()).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
  });
