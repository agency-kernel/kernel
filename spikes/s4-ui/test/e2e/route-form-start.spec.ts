// k-form-start-values (G-PCW-12): a route form opened with a day and a time in its address shows them in its inputs,
// previews at once, sends them as typed, and sends what is typed over them; another address is another form.
import { test, expect, type Page, type Route } from '@playwright/test';
import { loadCalls } from '@s4/compiler';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const CALL = 'occurrences.create';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page) {
  const decl = loadCalls()[CALL];
  await page.route('**/docs/oakridge-tutoring/web-1/en/**/page.sessions/*.json', async (route) => {
    const doc = await (await route.fetch()).json();
    const visit = (n: any) => {
      if (n?.id === 'series_form') n.props = { call: CALL, inputs: ['title', 'starts_at'], title: 'New session', start_values: { title: 'params.what', starts_at: 'params.at' } };
      for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
    };
    visit(doc.root);
    doc.calls = { ...doc.calls, [CALL]: { method: decl.method, path: decl.path, input: decl.input, at: decl.at, preview: true } };
    return json(route, 200, doc);
  });
  // the coordinator may post it (the mock decides each call by the role's list, as the server's Cedar would)
  await page.route('**/data/oakridge-tutoring.json', async (route) => {
    const data = await (await route.fetch()).json();
    data.cedar.roles.coordinator.calls.push(CALL);
    return json(route, 200, data);
  });
  const posted: any[] = [];
  const previewed: any[] = [];
  await page.route('**/v1/**', async (route) => {
    const req = route.request();
    const [, kind, entity, id] = new URL(req.url()).pathname.split('/').filter(Boolean);
    if (req.method() === 'POST' && kind === 'occurrences') {
      (req.url().includes('dry_run=true') ? previewed : posted).push(JSON.parse(req.postData() || '{}'));
      return json(route, 200, { id: 'p1' });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id) return json(route, 404, { code: 'record.not_found' });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return { posted, previewed };
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`form-start ${name}: the inputs start with the address's values and stay the reader's to change`, async ({ page }) => {
    const { posted, previewed } = await setUp(page);
    await signIn(page, 't');
    const at = (q: string) => `${base}/?tenant=oakridge-tutoring&roles=coordinator&client=web-1&locale=en#/page.sessions?edit=o3&${q}`;
    await page.goto(at('what=Open%20day&at=2027-03-04T09:15'));
    const form = page.getByRole('form', { name: 'New session' });
    const box = (n: number) => form.locator('input').nth(n);
    await expect(box(0), `FORM START ${name}: the input is empty`).toHaveValue('Open day');
    await expect(box(1)).toHaveValue('2027-03-04T09:15');
    await expect.poll(() => previewed.length, { message: `FORM START ${name}: no preview as it opens` }).toBe(1);
    const instant = await page.evaluate(() => new Date('2027-03-04T09:15').toISOString());
    expect(previewed[0]).toEqual({ title: 'Open day', starts_at: instant });
    await box(0).fill('Visit');
    await form.getByRole('button', { name: /save/i }).click();
    await expect.poll(() => posted).toEqual([{ title: 'Visit', starts_at: instant }]);
    // another day of the calendar, the drawer still open: another form, and a value no input can hold is left out
    await page.goto(at('what=Other&at=tomorrow'));
    await expect(box(0), `FORM START ${name}: the last form's values stay`).toHaveValue('Other');
    await expect(box(1)).toHaveValue('');
  });
}
