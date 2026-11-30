// Screenshots for the back-office test write-up: both agencies, desktop and phone width, real API, invented data.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { signIn } from '../sign-in';

type Seeded = Record<string, { tokens: Record<string, string>; ids: Record<string, string> }>;
const seeded = (): Seeded => JSON.parse(readFileSync(new URL('../../out/seeded.json', import.meta.url), 'utf8'));
const OUT = new URL('../../../bo-learners/shots/', import.meta.url).pathname;
const A = 'oakridge-tutoring';
const B = 'lumen-learning';

async function open(page: Page, tenant: string, role: string, args = '') {
  await signIn(page, seeded()[tenant].tokens[role]);
  await page.goto(`/?tenant=${tenant}&roles=${role}&client=web-1&locale=en#/page.learners${args ? `?${args}` : ''}`);
  await page.locator('.app[data-state="ready"]').waitFor();
  await page.locator('.records tbody tr, .records .card').first().waitFor(); // rows loaded, not the empty first paint
  await expect(page.locator('.records [data-total]').first()).not.toHaveAttribute('data-total', '0');
}
const shot = (page: Page, name: string) => page.screenshot({ path: `${OUT}${name}.png`, fullPage: true });

test('agency A, manager: list with a filter, KPI cards, detail drawer, edit form with a validation error', async ({ page }) => {
  await open(page, A, 'manager');
  await shot(page, 'a-kpi-cards-and-list');
  // the three KPI cards: the box around the tiles, with a margin
  const boxes = await Promise.all(['kpi_active', 'kpi_remote', 'kpi_archived'].map((id) => page.locator(`[data-node="${id}"]`).boundingBox()));
  const xs = boxes.map((b) => b!.x), ys = boxes.map((b) => b!.y);
  const x = Math.max(0, Math.min(...xs) - 16), y = Math.max(0, Math.min(...ys) - 16);
  const right = Math.max(...boxes.map((b) => b!.x + b!.width)) + 16, bottom = Math.max(...boxes.map((b) => b!.y + b!.height)) + 16;
  await expect(page.locator('[data-node="kpi_active"]')).toHaveAttribute('data-value', '14');
  await page.screenshot({ path: `${OUT}a-kpi-cards.png`, clip: { x, y, width: right - x, height: bottom - y } });
  const term = page.locator('[data-node="filters"] [data-group] > [data-field="level"]').first();
  await term.locator('select').first().selectOption('in');
  await term.locator('input[value="middle"]').check();
  await page.locator('[data-node="filters"]').getByRole('button', { name: 'Apply' }).click();
  await expect(page.locator('.records [data-total]').first()).not.toHaveAttribute('data-total', '14');
  await shot(page, 'a-manager-list-filtered');
  await page.locator('[data-node="filters"]').getByRole('button', { name: 'Clear' }).click();
  await page.getByRole('link', { name: 'Ortiz' }).click();
  await expect(page.getByRole('dialog', { name: 'Learner' })).toContainText('Ortiz');
  await shot(page, 'a-detail-drawer');
  await page.getByRole('dialog', { name: 'Learner' }).getByRole('link', { name: 'Edit' }).click();
  const form = page.getByRole('dialog', { name: 'Edit learner' });
  await form.getByLabel('First name *').fill('B');
  await form.getByLabel('Email').fill('not-an-email');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(form.getByRole('alert').first()).toBeVisible();
  await shot(page, 'a-edit-validation-error');
});

test('agency A, coordinator: own sites only', async ({ page }) => {
  await open(page, A, 'coordinator');
  await expect(page.locator('.records [data-total]').first()).toHaveAttribute('data-total', '9');
  await shot(page, 'a-coordinator-list-own-sites');
});

test('agency B, manager: cards and side detail', async ({ page }) => {
  await open(page, B, 'manager');
  await page.locator('.records .card').first().waitFor();
  await page.locator('.records').getByRole('link').first().click();
  await expect(page.locator('[data-node="detail"]')).toBeVisible();
  await shot(page, 'b-cards-and-side-detail');
});

test.describe('phone width', () => {
  test.use({ viewport: { width: 390, height: 844 } });
  test('agency A at 390 px', async ({ page }) => {
    await open(page, A, 'manager');
    await shot(page, 'a-phone-390');
  });
  test('agency B at 390 px', async ({ page }) => {
    await open(page, B, 'manager');
    await shot(page, 'b-phone-390');
  });
});
