// G-PCW-36: a module route's time of day (`widget: minutes` on an int input in calls.yaml, a proposal's
// `start_minute`) is a time field on the web and a HH:mm field on the phone, and goes out as minutes after midnight:
// staff type 17:30, never 1050. The sessions page's series dialog is turned into the proposal form in the served
// document; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { loadCalls } from '@s4/compiler';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const CALL = 'matching.propose';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page) {
  const decl = loadCalls()[CALL];
  await page.route('**/docs/oakridge-tutoring/web-1/en/**/page.sessions/*.json', async (route) => {
    const doc = await (await route.fetch()).json();
    const visit = (n: any) => {
      if (n?.id === 'series_form') n.props = { call: CALL, inputs: ['start_minute', 'end_minute'], title: 'Propose' };
      for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
    };
    visit(doc.root);
    doc.calls = { ...doc.calls, [CALL]: { method: decl.method, path: decl.path, input: decl.input, at: decl.at } };
    return json(route, 200, doc);
  });
  // the coordinator may post the proposal (the mock decides each call by the role's list, as the server's Cedar would)
  await page.route('**/data/oakridge-tutoring.json', async (route) => {
    const data = await (await route.fetch()).json();
    data.cedar.roles.coordinator.calls.push(CALL);
    return json(route, 200, data);
  });
  const posted: unknown[] = [];
  await page.route('**/v1/**', async (route) => {
    const req = route.request();
    const [, kind, entity, id] = new URL(req.url()).pathname.split('/').filter(Boolean);
    if (req.method() === 'POST' && kind === 'matching') {
      posted.push(JSON.parse(req.postData() || '{}'));
      return json(route, 200, { id: 'p1' });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id) return json(route, 404, { code: 'record.not_found' });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return posted;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`${name}: a time of day is typed as a time and sent as its minutes`, async ({ page }) => {
    const posted = await setUp(page);
    const errors: string[] = [];
    page.on('pageerror', (e) => errors.push(e.message));
    await signIn(page, 't');
    await page.goto(`${base}/?tenant=oakridge-tutoring&roles=coordinator&client=web-1&locale=en#/page.sessions?edit=o3`);
    const form = page.getByRole('form', { name: 'Propose' });
    const start = name === 'web' ? form.locator('[data-input="start_minute"] input') : form.locator('input').first();
    const end = name === 'web' ? form.locator('[data-input="end_minute"] input') : form.locator('input').nth(1);
    if (name === 'web') await expect(start, 'ROUTE TIME: NOT A TIME FIELD').toHaveAttribute('type', 'time');
    else await expect(start).toHaveAttribute('placeholder', 'HH:mm');
    await start.fill('17:30');
    await end.fill('18:45');
    await form.getByRole('button', { name: /Save|Send|Submit/ }).click();
    await expect.poll(() => posted, { message: 'ROUTE TIME: 17:30 IS NOT SENT AS 1050' }).toEqual([{ start_minute: 1050, end_minute: 1125 }]);
    expect(errors).toEqual([]);
  });
}
