// k-ui-refused-read-no-crash, web and native, on the learners page (records API mocked): a read the server refuses
// for load (429) is asked again after its Retry-After; a refused meta is never kept (no "cannot be shown", the filter
// bar keeps working); a list whose read stays refused shows its load error with a Retry, never "0 of 0".
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown, headers: Record<string, string> = {}) => route.fulfill({ status, contentType: 'application/json', headers, body: JSON.stringify(body) });
/** The client asks a refused read at most this many more times (runtime/src/retry.ts READ_RETRIES). */
const READS = 3;
const BUSY = { code: 'limits.rate', params: {} };
const ROWS = [{ id: 'l-1', first_name: 'Ada', last_name: 'Lovelace', level: 'middle', status: 'active', can: {} }];
/** For each read of a kind (`meta`, `list`), the n-th answer: true refuses it with a 429 (Retry-After 0). */
type Opts = { meta?: (n: number) => boolean; list?: (n: number) => boolean; data?: (n: number) => boolean; theme?: (n: number) => boolean };

async function open(page: Page, base: string, o: Opts = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  const asked = { meta: 0, list: 0, data: 0, theme: 0 };
  // the shell's own files: the tenant data and the theme, refused as the API is when asked to
  await page.route(`**/data/${TENANT}.json`, (route) => (o.data?.(asked.data++) ? json(route, 429, BUSY, { 'retry-after': '0' }) : json(route, 200, data)));
  await page.route(`**/theme/${TENANT}/**`, (route) => (o.theme?.(asked.theme++) ? json(route, 429, BUSY, { 'retry-after': '0' }) : route.fallback()));
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta' && entity === 'learner') return o.meta?.(asked.meta++) ? json(route, 429, BUSY, { 'retry-after': '0' }) : json(route, 200, meta(entity));
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 1, by: { status: { active: 1 } } });
    if (kind === 'records' && entity === 'learner' && !id) return o.list?.(asked.list++) ? json(route, 429, BUSY, { 'retry-after': '0' }) : json(route, 200, { items: ROWS, total: 1, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return asked;
}

// A block that fails to draw shows the registry's fallback; the native build also shows it for blocks it does not
// draw yet, so each check compares with the same page read without a refusal.
const fallbacks = (page: Page) => page.locator('[data-fallback="unknown-block"], [data-testid="unknown-block"]');
async function baseline(page: Page, base: string): Promise<number> {
  const other = await page.context().newPage();
  await open(other, base);
  await expect(other.getByText('Lovelace').first()).toBeVisible();
  const n = await fallbacks(other).count();
  await other.close();
  return n;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`REFUSED READ ${name}: A 429 IS ASKED AGAIN AND THE PAGE READS`, async ({ page }) => {
    const usual = await baseline(page, base);
    const asked = await open(page, base, { meta: (n) => n === 0, list: (n) => n === 0 });
    await expect(page.getByText('Lovelace').first(), `REFUSED READ ${name}: THE LIST IS READ AFTER A 429`).toBeVisible();
    expect(asked.list).toBeGreaterThanOrEqual(2);
    await expect(fallbacks(page)).toHaveCount(usual);
  });

  test(`REFUSED READ ${name}: A META THAT STAYS REFUSED NEVER BREAKS THE SCREEN`, async ({ page }) => {
    const usual = await baseline(page, base);
    const asked = await open(page, base, { meta: () => true });
    // the filter bar and the cells read the meta: none of them falls over (checked once the page has read all it asks)
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(300);
    await expect(fallbacks(page), `REFUSED READ ${name}: NO BLOCK CRASHES ON A REFUSED META`).toHaveCount(usual);
    await expect(page.getByText('Lovelace').first()).toBeVisible();
    expect(asked.meta, 'a refused meta is asked again after its Retry-After').toBeGreaterThan(READS);
  });

  test(`REFUSED READ ${name}: A LIST THAT STAYS REFUSED SHOWS ITS ERROR AND A RETRY`, async ({ page }) => {
    let refuse = true;
    await open(page, base, { list: () => refuse });
    const alert = page.getByRole('alert').filter({ has: page.getByRole('button', { name: 'Retry' }) }).first();
    await expect(alert, `REFUSED READ ${name}: A REFUSED LIST SHOWS ITS LOAD ERROR`).toBeVisible();
    await expect(page.getByText(/\b0 of 0\b|0–0 of 0/), `REFUSED READ ${name}: NEVER 0 OF 0`).toHaveCount(0);
    refuse = false;
    await alert.getByRole('button', { name: 'Retry' }).click();
    await expect(page.getByText('Lovelace').first()).toBeVisible();
  });
}


for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  // rev6 #223: a meta refused through every ask is read again by the page's Retry, so the page reads as unrefused
  test(`REFUSED READ ${name}: RETRY BRINGS A REFUSED META BACK`, async ({ page }) => {
    let refuse = true;
    const asked = await open(page, base, { meta: () => refuse, list: () => refuse });
    const alert = page.getByRole('alert').filter({ has: page.getByRole('button', { name: 'Retry' }) }).first();
    await expect(alert).toBeVisible();
    await expect.poll(() => asked.meta).toBeGreaterThan(READS);
    const before = asked.meta;
    refuse = false;
    await alert.getByRole('button', { name: 'Retry' }).click();
    await expect(page.getByText('Lovelace').first()).toBeVisible();
    await expect.poll(() => asked.meta, { message: `REFUSED READ ${name}: RETRY ASKS THE META AGAIN` }).toBeGreaterThan(before);
    await expect(page.getByText('Last name', { exact: true }).first(), `REFUSED READ ${name}: THE PAGE READS ITS LABELS AFTER RETRY`).toBeVisible();
  });

  // rev6 #223: the shell's tenant data and theme files, refused through every ask, show the shell's error and Retry,
  // never a blank page or a refusal kept as the theme
  for (const file of ['data', 'theme'] as const)
    test(`REFUSED READ ${name}: A REFUSED ${file.toUpperCase()} FILE SHOWS THE SHELL'S ERROR`, async ({ page }) => {
      let refuse = true;
      const asked = await open(page, base, { [file]: () => refuse });
      const alert = page.getByRole('alert').filter({ hasText: 'This cannot be shown right now.' }).filter({ has: page.getByRole('button', { name: 'Retry' }) });
      await expect(alert, `REFUSED READ ${name}: A REFUSED ${file.toUpperCase()} FILE IS AN ERROR WITH RETRY`).toBeVisible();
      expect(asked[file]).toBeGreaterThan(READS);
      refuse = false;
      await alert.getByRole('button', { name: 'Retry' }).click();
      await expect(page.getByText('Lovelace').first()).toBeVisible();
    });
}
