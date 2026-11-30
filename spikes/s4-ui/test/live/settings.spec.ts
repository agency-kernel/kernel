// Agency settings (page.settings, settings@1) against the real kernel API (`/v1/settings`): a network-wide
// coordinator (the tutoring pack's `admin.roles`, managing every unit: tenant values are set by tenant-wide admins only)
// changes a setting with live validation and puts it back; a site's coordinator reads them without editing; a tutor
// gets no settings at all; a save on a stale read is refused, read again with the other admin's value shown beside
// this one's, and saved on the new version. Data: the
// `agency-reports` tenant of crates/server/tests/seed/reports.json. Keys are addressed by `data-key`, not by label.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { signIn } from '../sign-in';

type Seeded = Record<string, { tokens: Record<string, string>; ids: Record<string, string> }>;
const DATA = 'agency-reports';
const UI = 'oakridge-tutoring';
const seeded = (): Seeded[string] => JSON.parse(readFileSync(new URL('../../out/seeded.json', import.meta.url), 'utf8'))[DATA];
/** An int key a tenant may set, bounded 0 to 120 (packs/core/config-registry.yaml). */
const KEY = 'occurrence.late_alert_minutes';

test.describe.configure({ mode: 'serial' });

async function open(page: Page, who: string, role: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  // another reader on the same URL: a fresh load, so the page signs in again (a hash change would not reload)
  await page.goto('about:blank');
  await signIn(page, seeded().tokens[who]);
  await page.goto(`/?tenant=${UI}&roles=${role}&client=web-1&locale=en#/page.settings`);
  await page.locator('.app[data-state="ready"]').waitFor();
  await page.locator('form[data-node=settings] [data-key]').first().waitFor();
  return errors;
}
const item = (page: Page, key: string) => page.locator(`form[data-node=settings] [data-key="${key}"]`);
const field = (page: Page, key: string) => item(page, key).locator('input, select').first();
const save = (page: Page) => page.locator('form[data-node=settings]').getByRole('button', { name: 'Save' });
const notice = (page: Page) => page.locator('form[data-node=settings] [data-notice]');

test('a network-wide coordinator changes a setting: refused out of range while typing, saved, then back to the default', async ({ page }) => {
  const errors = await open(page, 'net_coordinator', 'coordinator');
  await expect(item(page, 'tenant.time_zone')).toBeVisible();
  await field(page, KEY).fill('500');
  await expect(item(page, KEY).getByRole('alert')).toContainText('between 0 and 120');
  await field(page, KEY).fill('25');
  await expect(page.locator('form[data-node=settings]')).toHaveAttribute('data-preview', 'ok');
  await save(page).click();
  await expect(notice(page)).toHaveText('Saved.');
  await expect(item(page, KEY)).toHaveAttribute('data-source', 'tenant');
  await expect(field(page, KEY)).toHaveValue('25');
  // read again from the server: the value is stored
  await page.reload();
  await page.locator('form[data-node=settings] [data-key]').first().waitFor();
  await expect(field(page, KEY)).toHaveValue('25');
  // back to the pack or platform value
  await item(page, KEY).locator('[data-reset]').click();
  await save(page).click();
  await expect(notice(page)).toHaveText('Saved.');
  await expect(item(page, KEY)).not.toHaveAttribute('data-source', 'tenant');
  expect(errors).toEqual([]);
});

test("a site's coordinator reads the settings and changes nothing", async ({ page }) => {
  const errors = await open(page, 'coordinator', 'coordinator');
  await expect(field(page, KEY)).toBeDisabled();
  await expect(page.locator('form[data-node=settings] [data-reset]')).toHaveCount(0);
  await expect(save(page)).toBeDisabled();
  expect(errors).toEqual([]);
});

test('a tutor gets no settings', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await signIn(page, seeded().tokens.tutor);
  await page.goto(`/?tenant=${UI}&roles=tutor&client=web-1&locale=en#/page.settings`);
  await page.locator('.app[data-state="ready"]').waitFor();
  await expect(page.locator('form[data-node=settings] [role=alert]')).toBeVisible();
  await expect(page.locator('form[data-node=settings] [data-key]')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a save on a stale read is refused, read again with the change kept, and saved on the new version', async ({ browser }) => {
  const a = await browser.newPage();
  const b = await browser.newPage();
  await open(a, 'net_coordinator', 'coordinator');
  await open(b, 'admin', 'coordinator');
  // b's previews wait until its save has met the stale version, so the save is what finds it
  let previews!: () => void;
  const held = new Promise<void>((ok) => (previews = ok));
  await b.route('**/v1/settings?dry_run=true', async (route) => (await held, route.continue()));
  await field(a, KEY).fill('40');
  await save(a).click();
  await expect(notice(a)).toHaveText('Saved.');
  // b read the settings before a's save
  await field(b, KEY).fill('50');
  await save(b).click();
  await expect(notice(b)).toContainText('changed by someone else');
  previews();
  await expect(field(b, KEY)).toHaveValue('50'); // b's change, still on top
  await expect(item(b, KEY).locator('[data-moved]')).toHaveText('Changed by someone else: now 40'); // a's value, shown
  await save(b).click();
  await expect(notice(b)).toHaveText('Saved.');
  await b.reload();
  await b.locator('form[data-node=settings] [data-key]').first().waitFor();
  await expect(field(b, KEY)).toHaveValue('50');
  // put it back for the other tests
  await item(b, KEY).locator('[data-reset]').click();
  await save(b).click();
  await expect(notice(b)).toHaveText('Saved.');
  await a.close();
  await b.close();
});
