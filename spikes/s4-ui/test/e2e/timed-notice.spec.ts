// notice@2 (fx-scr-banner) in the web and native apps: a banner bound to a field and a time of one record comes, counts
// down and goes by itself, by the server's clock (the device's is three hours wrong here), and goes when the record says so.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const SERVER = Date.parse('2027-01-25T09:57:30Z');
const AHEAD = 3 * 3_600_000;
const banner = (id: string, props: object, actions: object[] = []) => ({ type: 'block', id, block: 'notice@2', props: { query: 'q.report_section.one', args: { id: 'params.id' }, ...props }, actions });

async function open(page: Page, base: string) {
  const record: any = { id: 'rs1', role: 'tutor', status: 'draft', summary: 'Fractions', due_at: '2027-01-25T10:00:00Z', version: 1 };
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.report'].layout = {
    type: 'stack',
    id: 'root',
    children: [
      banner('soon', { label: '{summary} closes in {left}', until: { field: 'due_at' }, when: { field: 'status', is: ['draft'] } }, [{ route: 'page.reports', label: 'All reports' }]),
      banner('late', { label: 'It is closed', tone: 'warning', from: { field: 'due_at' } }),
      { type: 'block', id: 'always', block: 'notice@1', props: { label: 'The page is here' } },
    ],
  };
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.clock.install({ time: SERVER + AHEAD });
  const json = async (route: Route, status: number, body: unknown) =>
    route.fulfill({ status, contentType: 'application/json', headers: { date: new Date((await page.evaluate(() => Date.now()).catch(() => SERVER + AHEAD)) - AHEAD).toUTCString() }, body: JSON.stringify(body) });
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id) return json(route, 200, record);
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.report?id=rs1`);
  await expect(page.getByText('The page is here')).toBeVisible();
  return record;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`banner ${name}: it counts down, goes and is followed by the next one, by the server's clock`, async ({ page }) => {
    await open(page, base);
    await expect(page.getByText('Fractions closes in 3 minutes'), 'THE BANNER GOES BY THE CLOCK OF THE DEVICE').toBeVisible();
    await expect(page.getByText('All reports')).toBeVisible();
    await expect(page.getByText('It is closed')).toHaveCount(0);
    await page.clock.runFor(60_000);
    await expect(page.getByText('Fractions closes in 2 minutes'), 'THE COUNTDOWN STANDS STILL').toBeVisible();
    await page.clock.runFor(120_000);
    await expect(page.getByText('It is closed'), 'THE BANNER DOES NOT COME AT ITS TIME').toBeVisible();
    await expect(page.getByText('Fractions closes')).toHaveCount(0);
  });

  test(`banner ${name}: another value of the field draws nothing`, async ({ page }) => {
    const record = await open(page, base);
    await expect(page.getByText('Fractions closes in 3 minutes')).toBeVisible();
    record.status = 'submitted';
    await page.reload();
    await expect(page.getByText('The page is here')).toBeVisible();
    await page.clock.runFor(5_000);
    await expect(page.getByText('Fractions closes')).toHaveCount(0);
  });
}
