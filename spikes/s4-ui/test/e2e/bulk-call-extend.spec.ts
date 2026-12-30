// G-PCW-33 (k-bulk-call-extend): staff run several pairs on to a later last day at once. The bulk bar asks the day as
// the route types it (a date), posts the pairs route with the picked pairs as `ids`, and lists, under each pair done,
// the dates it left out because their slot was taken. The records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const id = (n: number) => `00000000-0000-4000-8000-00000000d00${n}`;
const PAIRS = ['Adams', 'Brown'].map((last_name, i) => ({ id: id(i + 1), version: 3, last_name, first_name: 'Sam' }));
const EXTEND = { call: 'pairs.extend_many', label: 'Extend', ask: [{ field: 'until_on', label: 'Last day' }] };
const TAKEN = '2027-03-04T09:00:00Z';

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  // the list reads the pairs (engagements), whose route the call is
  files.tenant.queries['q.learners.list'] = { entity: 'engagement', kind: 'list', fields: ['id', 'first_name', 'last_name'] };
  files.tenant.calls = [...(files.tenant.calls ?? []), 'pairs.extend_many'];
  files.cedar.roles.manager.calls = [...files.cedar.roles.manager.calls, 'pairs.extend_many'];
  files.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'bar', block: 'bulk-bar@1', props: { targets: ['list'], actions: [EXTEND] } });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors.filter((e) => e.code.startsWith('ui.bulk.') || e.code.startsWith('ui.ref.'))).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (r) => {
    const parts = new URL(r.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(r, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (r) => json(r, 200, data));
  const sent: { path: string; body: unknown }[] = [];
  await page.route('**/v1/**', async (r) => {
    const url = new URL(r.request().url());
    const [, kind, entity, x] = url.pathname.split('/').filter(Boolean);
    if (kind === 'pairs' && r.request().method() === 'POST') {
      const body = r.request().postDataJSON();
      sent.push({ path: url.pathname, body });
      // the first pair runs on with one date left out (its slot is taken), the second with none
      const results = body.ids.map((p: string, i: number) => ({ item: i, id: p, outcome: 'ok', items: [], stopped: [], blocked: i === 0 ? [{ series_id: 's1', starts_at: TAKEN, code: 'occurrence.conflict', params: {} }] : [] }));
      return json(r, 200, { results });
    }
    if (kind === 'meta') return entity === 'engagement' ? json(r, 200, { ...meta('learner'), entity: 'engagement' }) : json(r, 404, {});
    if (kind === 'views') return json(r, 200, { items: [] });
    if (kind === 'records' && !x) return json(r, 200, { items: entity === 'engagement' ? PAIRS : [], total: 2, can: {} });
    return json(r, 404, { code: 'record.not_found' });
  });
  return sent;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`${name}: staff run the picked pairs on, the day asked as a date, and see the dates left out`, async ({ page }) => {
    const errors: string[] = [];
    page.on('pageerror', (e) => errors.push(e.message));
    const sent = await setUp(page);
    await page.setViewportSize({ width: 1400, height: 900 });
    await signIn(page, 't');
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    await page.getByRole('checkbox', { name: 'Select the rows on this page' }).click();
    const bar = page.getByRole('region', { name: 'Selected rows' });
    await bar.getByRole('button', { name: 'Extend' }).click();
    if (name === 'web') {
      const day = bar.locator('input[type="date"]');
      await expect(day, 'BULK EXTEND: THE LAST DAY IS NOT ASKED AS A DATE').toHaveCount(1);
      await day.fill('2027-04-30');
    } else await bar.getByRole('textbox', { name: 'Last day' }).fill('2027-04-30');
    await bar.getByRole('button', { name: 'Extend' }).click();
    await expect
      .poll(() => sent, { message: `BULK EXTEND ${name.toUpperCase()}: THE PICKED PAIRS ARE NOT SENT TO THE ROUTE` })
      .toEqual([{ path: '/v1/pairs/extend', body: { ids: PAIRS.map((p) => p.id), until_on: '2027-04-30' } }]);
    await expect(bar.getByText('2 succeeded, 0 refused')).toBeVisible();
    await expect(bar.getByText(/Left out, slot taken: .*Mar/), `BULK EXTEND ${name.toUpperCase()}: THE DATES LEFT OUT ARE NOT SAID`).toHaveCount(1);
    expect(errors).toEqual([]);
  });
