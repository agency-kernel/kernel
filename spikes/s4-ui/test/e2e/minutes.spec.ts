// Minutes after local midnight (G62) in the browser: an availability slot's `start_minute` and `end_minute` (ints) with
// `widget: minutes` are time inputs showing the stored minutes as HH:MM; a time picked is sent back as the integer, a
// cleared one as null. Web: oakridge's learners edit drawer made an availability edit form, the records API mocked.
// Native harness: northwind's visit report with an int field given the widget; typed text that is not a time is held
// as typed (marked invalid), never the minutes typed before.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';
import { withSlotForm } from '../minutes-fixture';

test.use({ timezoneId: 'Europe/London', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
const SLOT = { id: 'a1', start_minute: 1050, end_minute: 1140, note: null, status: 'active', version: 3, _can: { edit: true } };
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page) {
  const files: any = withSlotForm(structuredClone(loadTenant(TENANT)));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const writes: any[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'availability' && id === 'a1' && route.request().method() === 'PATCH') {
      const body = route.request().postDataJSON();
      if (!u.searchParams.get('dry_run')) writes.push(body);
      return json(route, 200, u.searchParams.get('dry_run') ? { record: { ...SLOT, ...body } } : { ...SLOT, ...body });
    }
    if (kind === 'records' && entity === 'availability' && id === 'a1') return json(route, 200, SLOT);
    if (kind === 'records' && id) return json(route, 404, { code: 'record.not_found' });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return writes;
}

test('G62: a slot is edited through time inputs and saved as minutes after midnight', async ({ page }) => {
  const writes = await setUp(page);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.learners?edit=a1`);
  const from = page.getByLabel(/^From/);
  const until = page.getByLabel(/^Until/);
  // the stored minutes shown as times of day, in time inputs
  await expect(from, 'G62: the stored minutes show as a time of day').toHaveValue('17:30');
  await expect(until).toHaveValue('19:00');
  await expect(from).toHaveAttribute('type', 'time');
  await expect(from).toHaveAttribute('data-widget', 'minutes');
  await from.fill('16:45');
  await until.fill('');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => writes.length).toBe(1);
  // the integers written back: 16:45 is 1005 minutes; the cleared end is null
  expect(writes[0].start_minute, 'G62: the picked time is sent as minutes after midnight').toBe(1005);
  expect(writes[0].end_minute).toBeNull();
  expect(errors).toEqual([]);
});

test('G62 native: HH:MM text holds the minutes once it reads as a time, and never the old minutes after', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const tenant = 'northwind-care';
  const files: any = structuredClone(loadTenant(tenant));
  const c = structuredClone(core);
  c.entities.visit_report.start_minute = { type: 'int' };
  // the family message shows only while the field holds 18:15 (1095): what the form holds, seen from outside
  const visit = (n: any) => {
    if (n?.block === 'form@2') {
      n.props.layout[0].fields.push({ field: 'start_minute', widget: 'minutes' });
      for (const g of n.props.layout) g.fields = g.fields.map((x: any) => (x?.field === 'family_message' ? { ...x, show_if: 'form.start_minute == 1095' } : x));
    }
    for (const v of Object.values(n ?? {})) if (v && typeof v === 'object') (Array.isArray(v) ? v : [v]).forEach(visit);
  };
  visit(files.pages['page.visit']);
  const { bundle, errors } = buildBundle(c, files);
  expect(errors).toEqual([]);
  const client = c.clients.find((x: any) => x.id === 'web-1')!;
  const data = { tenant, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${tenant}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['carer'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${tenant}.json`, (route) => json(route, 200, data));
  const pageErrors: string[] = [];
  page.on('pageerror', (e) => pageErrors.push(e.message));
  await signIn(page, 't');
  await page.goto(`${NATIVE}/?tenant=${tenant}&roles=carer&client=web-1&locale=en#/page.visit?id=v2`);
  const box = page.getByTestId('minutes');
  const family = page.getByText('Message for the family');
  await box.fill('18:15');
  await expect(family, 'G62 native: a typed time is held as its minutes').toBeVisible();
  await expect(box).not.toHaveAttribute('aria-invalid', 'true');
  // a partial time: the field no longer holds 1095, and the box says it is not a time
  await box.fill('18:1');
  await expect(family, 'G62 native: a partial time does not keep the old minutes').toBeHidden();
  await expect(box).toHaveAttribute('aria-invalid', 'true');
  await box.fill('18:15');
  await expect(family).toBeVisible();
  expect(pageErrors).toEqual([]);
});
