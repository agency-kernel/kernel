// G-UX-1 (loading states) and G37 (error states), web and native, on oakridge's learners page (records API mocked):
// - a block whose read is refused shows the reason as an alert with a Retry that reads again;
// - a tile reading a page data entry that is slow to come shows a loading state, then its value;
// - the shell shows a loading state while its document is on its way, and an error with Retry when it fails.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
type Opts = { record?: (n: number) => [number, unknown]; kpisDelay?: Promise<void>; kpis?: [number, unknown]; messages?: Record<string, string>; docs?: (route: Route) => Promise<boolean | void> | boolean | void };

async function open(page: Page, base: string, hash: string, o: Opts = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, async (route) => {
    // `docs` answers the document request itself, or returns true to let the page be served as usual
    if (o.docs && (await o.docs(route)) !== true) return;
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  let reads = 0;
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, { ...meta(entity), messages: { ...(meta(entity) as { messages?: Record<string, string> }).messages, ...o.messages } }) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') {
      if (o.kpisDelay) await o.kpisDelay;
      if (o.kpis) return json(route, o.kpis[0], o.kpis[1]);
      return json(route, 200, { total: 3, by: { status: { active: 3 } } });
    }
    if (kind === 'records' && entity === 'learner' && id === 'l-1' && o.record) {
      const [status, body] = o.record(reads++);
      return json(route, status, body);
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/${hash}`);
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`G37 ${name}: a refused read shows its reason and a Retry that reads again`, async ({ page }) => {
    await open(page, base, 'page.learners?id=l-1', {
      record: (n) => (n === 0 ? [403, { code: 'access.forbidden', params: {} }] : [200, { id: 'l-1', first_name: 'Ada', last_name: 'Lovelace', can: {} }]),
    });
    const alert = page.getByRole('alert').filter({ has: page.getByRole('button', { name: 'Retry' }) });
    await expect(alert, `G37 ${name}: ERROR STATE WITH RETRY`).toBeVisible();
    await alert.getByRole('button', { name: 'Retry' }).click();
    await expect(page.getByText('Lovelace').first(), `G37 ${name}: retry reads again`).toBeVisible();
  });

  test(`G37 ${name}: a tile whose page data read is refused shows the pack's own text for the reason`, async ({ page }) => {
    // the tile reads the page entry `kpis`: its metadata comes from that entry's query, as a detail's from its own
    await open(page, base, 'page.learners', {
      kpis: [403, { code: 'learner.kpis_closed', params: {} }],
      messages: { 'reason.learner.kpis_closed': 'Figures are closed until the term starts.' },
    });
    const tile = page.getByRole('region', { name: 'Active learners' });
    await expect(tile.getByRole('alert').filter({ hasText: 'Figures are closed until the term starts.' }), `G37 ${name}: TILE ERROR IN THE PACK'S WORDS`).toBeVisible();
  });

  test(`G-UX-1 ${name}: a tile waiting for its page data shows a loading state, then its value`, async ({ page }) => {
    let release!: () => void;
    const kpisDelay = new Promise<void>((r) => (release = r));
    await open(page, base, 'page.learners', { kpisDelay });
    // the KPI tile "Active learners" reads the page entry `kpis`
    const tile = page.getByRole('region', { name: 'Active learners' });
    await expect(tile.getByRole('status').filter({ hasText: 'Loading' }), `G-UX-1 ${name}: BLOCK LOADING SHOWN`).toBeVisible();
    release();
    await expect(tile.getByRole('status')).toHaveCount(0);
    await expect(tile.getByText('3', { exact: true }), `G-UX-1 ${name}: then its value`).toBeVisible();
  });

  test(`G-UX-1 ${name}: the shell shows a loading state, then an error with Retry when its document fails`, async ({ page }) => {
    let fail!: () => void;
    const failing = new Promise<void>((r) => (fail = r));
    // the first document request fails; the next ones are served
    let calls = 0;
    await open(page, base, 'page.learners', { docs: async (route) => (calls++ > 0 ? true : (await failing, await route.fulfill({ status: 500, body: 'down' }))) });
    await expect(page.getByRole('status').filter({ hasText: 'Loading' }).first(), `G-UX-1 ${name}: SHELL LOADING SHOWN`).toBeVisible();
    fail();
    const alert = page.getByRole('alert').filter({ hasText: 'This cannot be shown right now.' });
    await expect(alert, `G37 ${name}: SHELL ERROR IN WORDS`).toBeVisible();
    await expect(alert.getByRole('button', { name: 'Retry' })).toBeVisible();
    await expect(page.getByText('down')).toHaveCount(0);
    await alert.getByRole('button', { name: 'Retry' }).click();
    await expect(page.getByRole('region', { name: 'Active learners' }).getByText('3', { exact: true }), `G37 ${name}: SHELL RETRY LOADS THE PAGE`).toBeVisible();
    await expect(alert).toHaveCount(0);
  });
}
