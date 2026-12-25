// G-PCL-16 on the web and native: a drawer reads the list that opens it. Oakridge's learners list words the `mode`
// value `remote` as "Online" (`option_labels`); the record drawer opened from the list, and the edit drawer opened
// from that record, show "Online" too, not the field's own label. A drawer the list words nothing for keeps the
// field's label. The records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { horizontalOverflow, NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const RECORD = { id: 'l-1', first_name: 'Ada', last_name: 'Lovelace', email: null, birth_date: null, level: 'adult', mode: 'remote', status: 'active', can: {} };

async function open(page: Page, base: string, hash: string, worded: boolean) {
  const files: any = structuredClone(loadTenant(TENANT));
  const list = files.pages['page.learners'].layout.children.find((n: any) => n.id === 'list');
  expect(list, 'the learners page has its list').toBeTruthy();
  if (worded) list.props.option_labels = { mode: { remote: 'Online' } };
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 1, by: { status: { active: 1 } } });
    if (kind === 'records' && entity === 'learner' && id === 'l-1') return json(route, 200, RECORD);
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: [RECORD], total: 1, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?${hash}`);
}
const dialog = (page: Page) => page.getByRole('dialog');

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  for (const width of [375, 768, 1440]) {
    test(`G-PCL-16 ${name} ${width}: the record drawer words a value as its list does`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      await open(page, base, 'id=l-1', true);
      const d = dialog(page);
      await expect(d.getByText('Lovelace').first()).toBeVisible();
      await expect(d.getByText('Online', { exact: true }), `G-PCL-16 ${name}: DRAWER WORDED AS ITS LIST`).toBeVisible();
      await expect(d.getByText('remote', { exact: true })).toHaveCount(0);
      const o = await horizontalOverflow(page);
      expect(o.scroll, `G-PCL-16 ${name}: NO PAGE OVERFLOW at ${width}`).toBeLessThanOrEqual(o.client);
    });
  }

  test(`G-PCL-16 ${name}: the edit drawer opened from the record keeps the list's wording`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await open(page, base, 'edit=l-1', true);
    const d = dialog(page);
    await expect(d.getByText('Lovelace').first().or(d.locator('input').first())).toBeVisible();
    // the form's mode choice names its options with the list's words (a select's option on the web)
    const online = name === 'web' ? d.locator('option', { hasText: /^Online$/ }) : d.getByText('Online', { exact: true });
    await expect(online, `G-PCL-16 ${name}: EDIT DRAWER WORDED AS THE LIST`).toHaveCount(1);
    await expect(name === 'web' ? d.locator('option', { hasText: /^remote$/ }) : d.getByText('remote', { exact: true })).toHaveCount(0);
  });

  test(`G-PCL-16 ${name}: without the list's wording the drawer keeps the field's own label`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await open(page, base, 'id=l-1', false);
    const d = dialog(page);
    await expect(d.getByText('Lovelace').first()).toBeVisible();
    await expect(d.getByText('remote', { exact: true }), `G-PCL-16 ${name}: OWN LABEL WITHOUT WORDING`).toBeVisible();
    await expect(d.getByText('Online', { exact: true })).toHaveCount(0);
  });
}
