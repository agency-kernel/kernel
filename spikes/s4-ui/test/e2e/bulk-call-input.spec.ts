// G-PCW-66 (k-bulk-call-input): a value a bulk call asks is typed from the call's own input, as a command's is from its
// declared input. Staff extend the picked pairs to a last day: the bar asks the day as a date field (a `YYYY-MM-DD`
// box on native, as the native form types a day) and posts it with the picked rows. The records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const id = (n: number) => `00000000-0000-4000-8000-00000000d00${n}`;
const PAIRS = ['Adams', 'Brown'].map((last_name, i) => ({ id: id(i + 1), version: 2, last_name, first_name: 'Sam' }));
const EXTEND = { call: 'pairs.extend_many', label: 'Extend the pairs', ask: [{ field: 'until_on', label: 'Last day' }] };

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  // the list reads the engagements, whose module route the call is
  files.tenant.queries['q.learners.list'] = { entity: 'engagement', kind: 'list', fields: ['id', 'first_name', 'last_name'] };
  files.tenant.calls = [...(files.tenant.calls ?? []), 'pairs.extend_many'];
  files.cedar.roles.manager.calls = [...files.cedar.roles.manager.calls, 'pairs.extend_many'];
  files.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'bar', block: 'bulk-bar@1', props: { targets: ['list'], actions: [EXTEND] } });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors.filter((e) => e.code.startsWith('ui.bulk.'))).toEqual([]);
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
      return json(r, 200, { results: body.ids.map((p: string, i: number) => ({ item: i, id: p, outcome: 'ok' })) });
    }
    if (kind === 'meta') return entity === 'engagement' ? json(r, 200, { ...meta('learner'), entity: 'engagement' }) : json(r, 404, {});
    if (kind === 'views') return json(r, 200, { items: [] });
    if (kind === 'records' && !x) return json(r, 200, { items: entity === 'engagement' ? PAIRS : [], total: 2, can: {} });
    return json(r, 404, { code: 'record.not_found' });
  });
  return sent;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`${name}: a bulk call asks its last day as a day, and posts it with the picked rows`, async ({ page }) => {
    const errors: string[] = [];
    page.on('pageerror', (e) => errors.push(e.message));
    const sent = await setUp(page);
    await page.setViewportSize({ width: 1400, height: 900 });
    await signIn(page, 't');
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    await page.getByRole('checkbox', { name: 'Select the rows on this page' }).click();
    const bar = page.getByRole('region', { name: 'Selected rows' });
    await bar.getByRole('button', { name: 'Extend the pairs' }).click();
    const day = name === 'web' ? bar.locator('[data-ask="until_on"] input') : bar.getByRole('textbox', { name: 'Last day' });
    if (name === 'web') await expect(day, 'BULK CALL WEB: A LAST DAY IS NOT A DATE FIELD').toHaveAttribute('type', 'date');
    else await expect(day, 'BULK CALL NATIVE: A LAST DAY IS NOT TYPED AS A DAY').toHaveAttribute('placeholder', 'YYYY-MM-DD');
    // the call requires it: nothing is posted until it is given
    const go = bar.getByRole('button', { name: 'Extend the pairs' });
    if (name === 'web') await expect(go, 'BULK CALL: A REQUIRED DAY IS NOT ASKED').toBeDisabled();
    else await expect(go, 'BULK CALL: A REQUIRED DAY IS NOT ASKED').toHaveCount(0);
    await day.fill('2027-06-30');
    await go.click();
    await expect
      .poll(() => sent, { message: `BULK CALL ${name.toUpperCase()}: THE DAY IS NOT SENT WITH THE PICKED ROWS` })
      .toEqual([{ path: '/v1/pairs/extend', body: { until_on: '2027-06-30', ids: PAIRS.map((p) => p.id) } }]);
    await expect(bar.getByText('2 succeeded')).toBeVisible();
    expect(errors).toEqual([]);
  });
