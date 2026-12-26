// The platform team's Versions page (GET /v1/platform/packs and its dry run, ADR 029): the packs this server runs,
// what waits beside each, and the try of a new version on one agency, which changes nothing. Moving an agency has no
// endpoint yet: the page says so and offers no button. The product build against mocked endpoints, then the fixtures.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const at = '#/platform/versions';
const read = (f: string) => JSON.parse(readFileSync(new URL(`../../console/fixtures/${f}.json`, import.meta.url), 'utf8'));
const packs = read('platform-packs');
const tenants = read('platform-tenants');
const [first, second] = tenants.items;
const pack = (page: Page, id: string) => page.locator(`[data-pack="${id}"]`);
const tryCard = (page: Page) => page.locator('[data-section="try"]');

async function serve(page: Page, json: unknown = packs) {
  const asks: (string | undefined)[] = [];
  await page.route('**/v1/platform/tenants', (r) => r.fulfill({ json: tenants }));
  await page.route('**/v1/platform/packs', (r) => (asks.push(r.request().headers()['x-tenant']), r.fulfill({ json })));
  return asks;
}
/** The dry runs asked, each without X-Tenant (one with it is left out, so the asks a test expects are missing). */
async function dryRun(page: Page, answer: (url: URL) => { status?: number; json: unknown }) {
  const asked: URL[] = [];
  await page.route('**/v1/platform/packs/*/dry-run*', (r) => {
    // the agency is in the address, never in X-Tenant: the platform's read
    const u = new URL(r.request().url());
    if (r.request().headers()['x-tenant'] === undefined) asked.push(u);
    r.fulfill(answer(u));
  });
  return asked;
}
const run = (findings: unknown[]) => ({ pack: 'core', tenant: first.id, current: packs.items[0], candidate: packs.candidates[0], findings });

test('each pack says where it comes from and whether a new version waits; the digests are under Details', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  await expect(page.getByRole('heading', { name: 'Versions', level: 1 })).toBeVisible();
  await expect(page.getByTestId('contract')).toHaveText('This server answers version 220 of the public contract.');
  await expect(pack(page, 'core')).toContainText('Built into the product, used by every agency.');
  await expect(pack(page, 'core').locator('[data-next]')).toHaveText('A new version is waiting.');
  await expect(pack(page, 'core').locator('[data-next]')).toHaveAttribute('data-next', 'new');
  await expect(pack(page, 'core').locator('details.support')).toContainText('3f1c0a9e5b7d → 7e6d5c4b3a29');
  await expect(pack(page, 'tutoring').locator('[data-next]')).toHaveText('The version waiting is the same as this one.');
  await expect(pack(page, 'tutoring').locator('[data-next]')).toHaveAttribute('data-next', 'same');
  await expect(pack(page, 'tutoring').locator('details.support')).toContainText('9a8b7c6d5e4f');
  await expect(page.locator('[data-state="no-candidates"]')).toHaveCount(0);
  // the platform's own read: no agency named
  expect(asks.length).toBeGreaterThan(0);
  expect(asks.every((x) => x === undefined)).toBe(true);
});

test('trying a new version on an agency asks the dry run for that agency and words each finding; nothing moves', async ({ page }) => {
  await serve(page);
  const asked = await dryRun(page, () => ({ json: run([
    { kind: 'refused', code: 'upgrade.out_of_range', params: { key: 'series.max_occurrences', min: 1, max: 200, level: 'unpublished' } },
    { kind: 'stale', code: 'upgrade.overlay_stale', params: { path: 'screens.session.fields.room' } },
    { kind: 'default_changed', code: 'upgrade.default_changed', params: { key: 'tenant.week_starts_on', from: 'monday', to: 'sunday' } },
  ]) }));
  await open(page, LIVE, at, 1280);
  const card = tryCard(page);
  await card.getByLabel('Agency').selectOption(second.id);
  await card.getByRole('button', { name: 'Try it, change nothing' }).click();
  const found = card.getByTestId('findings');
  await expect(found).toHaveAttribute('data-count', '3');
  expect(asked.map((u) => [u.pathname, u.searchParams.get('tenant')])).toEqual([['/v1/platform/packs/core/dry-run', second.id]]);
  const rows = found.locator('.finding');
  await expect(rows.nth(0)).toContainText('A number they set is outside what the new version allows (1 to 200). (in changes not live yet)');
  await expect(rows.nth(0).locator('details.support')).toContainText('series.max_occurrences · upgrade.out_of_range');
  await expect(rows.nth(1)).toContainText('A change they made to a screen points at something the new version no longer has.');
  await expect(rows.nth(1).locator('details.support')).toContainText('screens.session.fields.room');
  await expect(rows.nth(2)).toContainText('starts at a different value');
  await expect(found).toContainText('Moving an agency to the new version is not connected yet.');
  await expect(page.getByRole('button', { name: /^Move/ })).toHaveCount(0);
  // another agency: the earlier answer is not shown for it
  await card.getByLabel('Agency').selectOption(first.id);
  await expect(card.getByTestId('findings')).toHaveCount(0);
});

test('an answer that comes after another agency was chosen is not shown under its name (review #205)', async ({ page }) => {
  await serve(page);
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route('**/v1/platform/packs/*/dry-run*', async (r) => {
    await held;
    await r.fulfill({ json: run([{ kind: 'refused', code: 'upgrade.key_removed', params: { key: 'tenant.old_key', level: 'tenant' } }]) }).catch(() => {});
  });
  await open(page, LIVE, at, 1280);
  const card = tryCard(page);
  await card.getByRole('button', { name: 'Try it, change nothing' }).click();
  await expect(card.getByRole('status')).toBeVisible();
  await card.getByLabel('Agency').selectOption(second.id);
  release();
  // the first agency's finding never reaches the second agency's card, and the page waits for a new try
  await expect(card.getByRole('button', { name: 'Try it, change nothing' })).toBeEnabled();
  await page.waitForTimeout(300);
  await expect(card.getByTestId('findings')).toHaveCount(0);
  await expect(card).not.toContainText('A setting they changed is gone');
});

test('no finding reads that nothing the agency changed is affected', async ({ page }) => {
  await serve(page);
  const asked = await dryRun(page, () => ({ json: run([]) }));
  await open(page, LIVE, at, 1280);
  await tryCard(page).getByRole('button', { name: 'Try it, change nothing' }).click();
  await expect(tryCard(page).getByTestId('findings')).toContainText('Nothing this agency changed is affected.');
  // the first agency, when none was chosen
  expect(asked[0].searchParams.get('tenant')).toBe(first.id);
});

test('a refused try says why in words: an agency not on this server, a role that may not', async ({ page }) => {
  await serve(page);
  let status = 404;
  await dryRun(page, () => ({ status, json: status === 404 ? { code: 'platform.unknown_tenant', params: {}, status } : { code: 'access.denied', params: {}, status } }));
  await open(page, LIVE, at, 1280);
  const go = tryCard(page).getByRole('button', { name: 'Try it, change nothing' });
  await go.click();
  await expect(tryCard(page).getByRole('alert')).toHaveText('This agency is not on this server.');
  status = 403;
  await go.click();
  await expect(tryCard(page).getByRole('alert')).not.toHaveText('This agency is not on this server.');
  await expect(tryCard(page).getByTestId('findings')).toHaveCount(0);
});

test('a server with no place for a new version says so and offers no try', async ({ page }) => {
  await serve(page, { ...packs, candidates: null });
  await open(page, LIVE, at, 1280);
  await expect(page.locator('[data-state="no-candidates"]')).toBeVisible();
  await expect(pack(page, 'core').locator('[data-next]')).toHaveText('No new version is waiting.');
  await expect(tryCard(page)).toHaveCount(0);
});

test('a pack added from a folder is never offered for a try; a new pack waiting is listed apart', async ({ page }) => {
  await serve(page, {
    contract: 220,
    items: [{ id: 'extra', origin: 'our-packs', digest: 'sha256:aa' }],
    candidates: [{ id: 'extra', origin: 'next', digest: 'sha256:bb' }, { id: 'more', origin: 'next', digest: 'sha256:cc' }],
  });
  await open(page, LIVE, at, 1280);
  await expect(pack(page, 'extra')).toContainText('Added from the folder our-packs.');
  await expect(page.locator('[data-section="fresh"]')).toContainText('more');
  await expect(tryCard(page)).toHaveCount(0);
});

test('fixtures build: the planned answer, in French', async ({ page }) => {
  await open(page, FIXTURES, at, 1280, '?locale=fr');
  await expect(pack(page, 'core').locator('[data-next]')).toHaveText('Une nouvelle version attend.');
  await expect(tryCard(page).getByRole('button', { name: 'Essayer, sans rien changer' })).toBeVisible();
});
