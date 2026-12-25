// G-PCA-13: the live records detail draws its header under the title, as the mock detail does: the `subtitle` fields
// joined with " · " (option and state labels, dates in their format, empty fields left out) and the `badges` as pills
// in their tone. Web and native, on oakridge's learners page with the records API mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const RECORD = { id: 'l-1', first_name: 'Ada', last_name: 'Lovelace', email: 'ada@example.test', birth_date: null, status: 'active', can: {} };

function withHeader(files: any) {
  let found = 0;
  const visit = (n: any) => {
    if (!n || typeof n !== 'object') return;
    if (n.block === 'detail@1' && n.props?.query === 'q.learner.one') {
      // birth_date is empty in the record: it is left out of the line
      n.props.subtitle = ['first_name', 'email', 'birth_date'];
      n.props.badges = [{ field: 'status', tone_map: { active: 'success' } }];
      // the status shows only as the badge, so the test sees the badge and not the field
      for (const sec of n.props.sections ?? []) sec.fields = sec.fields.filter((f: unknown) => f !== 'status');
      // an action to an outside address (`link`), drawn by the detail itself
      n.actions = [...(n.actions ?? []), { link: 'https://help.example.test/learners', label: 'Learner guide' }];
      found++;
    }
    for (const v of Object.values(n)) (Array.isArray(v) ? v : [v]).forEach(visit);
  };
  visit(files.pages['page.learners']);
  expect(found, 'the learners page has its records detail').toBeGreaterThan(0);
}

async function open(page: Page, base: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  withHeader(files);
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
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?id=l-1`);
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`G-PCA-13 ${name}: the records detail draws its subtitle and badges under the title`, async ({ page }) => {
    await open(page, base);
    await expect(page.getByText('Lovelace').first()).toBeVisible();
    await expect(page.getByText('Ada · ada@example.test', { exact: true }), `G-PCA-13 ${name}: SUBTITLE DRAWN`).toBeVisible();
    await expect(page.getByText('Active', { exact: true }).first(), `G-PCA-13 ${name}: BADGE DRAWN`).toBeVisible();
  });
}

// rev8 #210 FYI: a `link` action of the records detail goes to its own address (`href`), not to a route it does not have;
// the native detail draws it too.
for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  for (const width of [375, 1440])
    test(`DETAIL LINK ${name} ${width}: A LINK ACTION OF THE RECORDS DETAIL GOES TO ITS ADDRESS`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      await open(page, base);
      await expect(page.getByText('Lovelace').first()).toBeVisible();
      const link = page.getByRole('link', { name: 'Learner guide' });
      await expect(link, `DETAIL LINK ${name}: THE LINK ACTION IS DRAWN`).toHaveCount(1);
      await expect(link, `DETAIL LINK ${name}: IT GOES TO ITS HREF`).toHaveAttribute('href', 'https://help.example.test/learners');
      // web: another site opens in a new tab, without a handle back to this page (rev7 #237)
      if (name === 'web') {
        await expect(link, 'DETAIL LINK web: IT OPENS A NEW TAB').toHaveAttribute('target', '_blank');
        await expect(link, 'DETAIL LINK web: WITHOUT A HANDLE BACK TO THIS PAGE').toHaveAttribute('rel', /\bnoopener\b.*\bnoreferrer\b|\bnoreferrer\b.*\bnoopener\b/);
      }
      await expect(link, `DETAIL LINK ${name} ${width}: THE LINK IS ON SCREEN`).toBeInViewport();
      const o = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      expect(o, `DETAIL LINK ${name} ${width}: NO PAGE OVERFLOW`).toBeLessThanOrEqual(0);
    });
