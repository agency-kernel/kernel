// k-route-form-yes-no (G-PCW-42): a route form's yes/no input is a labelled checkbox; one that is always sent starts at
// no, and the answer goes out as a boolean, in the preview as in the write.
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
      if (n?.id === 'series_form') n.props = { call: CALL, inputs: ['title', 'allow_closed_day', 'remind'], title: 'New session' };
      for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
    };
    visit(doc.root);
    doc.strings = { ...doc.strings, [`call.${CALL}.allow_closed_day`]: 'Allow it on a closed day', [`call.${CALL}.remind`]: 'Remind them' };
    doc.calls = { ...doc.calls, [CALL]: { method: decl.method, path: decl.path, input: [...decl.input, { name: 'remind', type: 'bool' }], at: decl.at, preview: true } };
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
      const dry = req.url().includes('dry_run=true');
      const body = JSON.parse(req.postData() || '{}');
      (dry ? previewed : posted).push(body);
      if (!body.allow_closed_day) return json(route, 422, { code: 'field.invalid', params: { field: 'allow_closed_day' } });
      return json(route, 200, { id: 'p1' });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id) return json(route, 404, { code: 'record.not_found' });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return { posted, previewed };
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`form-yes-no ${name}: a checkbox that starts at no and sends a boolean`, async ({ page }) => {
    const { posted, previewed } = await setUp(page);
    await signIn(page, 't');
    await page.goto(`${base}/?tenant=oakridge-tutoring&roles=coordinator&client=web-1&locale=en#/page.sessions?edit=o3`);
    const form = page.getByRole('form', { name: 'New session' });
    const box = form.getByRole('checkbox', { name: 'Allow it on a closed day' });
    await expect(box, `FORM YES NO ${name}: no checkbox`).not.toBeChecked();
    // the optional one alone says it is not answered
    const remind = form.getByRole('checkbox', { name: 'Remind them' });
    await expect(form.getByText('Not set'), `FORM YES NO ${name}: only the optional one is unset`).toHaveCount(1);
    if (name === 'web') await expect(remind).toHaveJSProperty('indeterminate', true);
    else await expect(remind).toHaveAttribute('aria-checked', 'mixed');
    await form.locator('input').first().fill('Open day');
    // refused at the box it names, in the preview, with a no that was sent
    await expect.poll(() => previewed.at(-1), { message: `FORM YES NO ${name}: the no was not sent` }).toEqual({ title: 'Open day', allow_closed_day: false });
    await expect(box).toHaveAttribute('aria-invalid', 'true');
    if (name === 'web') await expect(box, 'FORM YES NO web: the box is not described by its refusal').toHaveAccessibleDescription(/\S/);
    // by keyboard, as any checkbox
    await box.focus();
    await page.keyboard.press('Space');
    await expect(box).toBeChecked();
    await expect(box).not.toHaveAttribute('aria-invalid', 'true');
    // an optional answer is given, then taken back: nothing is sent for it; the required one has no way back to unset
    const clear = form.getByRole('button', { name: /^Clear/ });
    await expect(clear, `FORM YES NO ${name}: a required answer cannot be cleared`).toHaveCount(0);
    await remind.click();
    await expect.poll(() => previewed.at(-1), { message: `FORM YES NO ${name}: the optional yes was not sent` }).toEqual({ title: 'Open day', allow_closed_day: true, remind: true });
    await expect(clear, `FORM YES NO ${name}: an optional answer can be cleared`).toHaveCount(1);
    await clear.click();
    await expect(form.getByText('Not set')).toHaveCount(1);
    await form.getByRole('button', { name: /save/i }).click();
    await expect.poll(() => posted, { message: `FORM YES NO ${name}: the yes was not sent` }).toEqual([{ title: 'Open day', allow_closed_day: true }]);
  });
}
