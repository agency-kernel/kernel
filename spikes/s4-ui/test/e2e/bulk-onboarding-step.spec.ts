// G-PCW-53 (k-bulk-onboarding-step): staff validate several people's records at once. The bulk bar posts the
// onboarding module's step route with the picked people as `ids`; the route judges each as the single step, and the bar
// sums up its answer: one validated, one refused with the step's own reason. The records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const id = (n: number) => `00000000-0000-4000-8000-00000000c00${n}`;
const PEOPLE = ['Adams', 'Brown'].map((last_name, i) => ({ id: id(i + 1), version: 3, last_name, first_name: 'Sam' }));
const VALIDATE = { call: 'onboarding.step_many', args: { step: "'validation'" }, label: 'Validate the record', confirm: 'Validate the picked records?' };

async function setUp(page: Page, action: Record<string, unknown> = VALIDATE) {
  const files: any = structuredClone(loadTenant(TENANT));
  // the list reads the kernel's person entity, whose module route the call is
  files.tenant.queries['q.learners.list'] = { entity: 'individual', kind: 'list', fields: ['id', 'first_name', 'last_name'] };
  files.tenant.calls = [...(files.tenant.calls ?? []), 'onboarding.step_many'];
  files.cedar.roles.manager.calls = [...files.cedar.roles.manager.calls, 'onboarding.step_many'];
  files.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'bar', block: 'bulk-bar@1', props: { targets: ['list'], actions: [action] } });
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
    if (kind === 'onboarding' && r.request().method() === 'POST') {
      const body = r.request().postDataJSON();
      sent.push({ path: url.pathname, body });
      const results = body.ids.map((p: string, i: number) => (i === 0 ? { item: i, id: p, outcome: 'ok', status: 'active' } : { item: i, id: p, outcome: 'refused', code: 'onboarding.step_done', params: {} }));
      return json(r, 200, { results });
    }
    if (kind === 'meta') return entity === 'individual' ? json(r, 200, { ...meta('learner'), entity: 'individual' }) : json(r, 404, {});
    if (kind === 'views') return json(r, 200, { items: [] });
    if (kind === 'records' && !x) return json(r, 200, { items: entity === 'individual' ? PEOPLE : [], total: 2, can: {} });
    return json(r, 404, { code: 'record.not_found' });
  });
  return sent;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`${name}: staff validate the picked records in one go, each judged as the single step`, async ({ page }) => {
    const errors: string[] = [];
    page.on('pageerror', (e) => errors.push(e.message));
    const sent = await setUp(page);
    await page.setViewportSize({ width: 1400, height: 900 });
    await signIn(page, 't');
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    await page.getByRole('checkbox', { name: 'Select the rows on this page' }).click();
    const bar = page.getByRole('region', { name: 'Selected rows' });
    await bar.getByRole('button', { name: 'Validate the record' }).click();
    await expect(bar.getByText('Validate the picked records?')).toBeVisible();
    await bar.getByRole('button', { name: 'Validate the record' }).click();
    await expect
      .poll(() => sent, { message: `BULK CALL ${name.toUpperCase()}: THE PICKED PEOPLE ARE NOT SENT TO THE STEP ROUTE` })
      .toEqual([{ path: '/v1/onboarding/steps/validation', body: { ids: PEOPLE.map((p) => p.id) } }]);
    await expect(bar.getByText('1 succeeded, 1 refused')).toBeVisible();
    expect(errors).toEqual([]);
  });

// G-PCW-51 over a call: the route gets only the picked rows the action's rule holds for; the others are named
for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`${name}: a call action is sent only the picked rows its show_if holds for`, async ({ page }) => {
    const errors: string[] = [];
    page.on('pageerror', (e) => errors.push(e.message));
    const sent = await setUp(page, { ...VALIDATE, show_if: "row.last_name != 'Brown'" });
    await page.setViewportSize({ width: 1400, height: 900 });
    await signIn(page, 't');
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    await page.getByRole('checkbox', { name: 'Select the rows on this page' }).click();
    const bar = page.getByRole('region', { name: 'Selected rows' });
    await bar.getByRole('button', { name: 'Validate the record' }).click();
    await bar.getByRole('button', { name: 'Validate the record' }).click();
    await expect
      .poll(() => sent, { message: `BULK CALL RULE ${name.toUpperCase()}: A ROW THE RULE LEAVES OUT IS SENT` })
      .toEqual([{ path: '/v1/onboarding/steps/validation', body: { ids: [PEOPLE[0].id] } }]);
    await expect(bar.getByText('1 not concerned, left out:'), `BULK CALL RULE ${name.toUpperCase()}: THE ROWS LEFT OUT ARE LISTED`).toBeVisible();
    expect(errors).toEqual([]);
  });
