// Agency settings on the records API, mocked (page.route) to the documented shape of `GET` and `PATCH /v1/settings`
// (docs/ui-directory-settings-api.md section 2): each key with the widget its type calls for, where its value comes
// from, live validation by dry run with each refusal at its key, the save with its version, and a stale version
// (409) read again with the person's changes kept.
import { test, expect, type Page, type Route } from '@playwright/test';
import { DEV, WEB } from './util';
import { signIn } from '../sign-in';

type Item = { key: string; type: string; label: string; value: unknown; source: string; default: unknown; min: number | null; max: number | null; options: string[]; can_edit: boolean; unit?: string };
const ITEMS = (): Item[] => [
  { key: 'tenant.time_zone', type: 'time_zone', label: 'Time zone', value: 'Europe/London', source: 'tenant', default: 'UTC', min: null, max: null, options: [], can_edit: true },
  { key: 'occurrence.late_alert_minutes', type: 'int', label: 'Late alert after (minutes)', value: 15, source: 'platform', default: 15, min: 0, max: 120, options: [], can_edit: true },
  { key: 'calendar.closed_days', type: 'date_list', label: 'Closed days', value: ['2026-12-25'], source: 'pack', default: ['2026-12-25'], min: null, max: 400, options: [], can_edit: true },
  // the API sends allowed values only (`allowed: Vec<String>`); their labels are the renderer's platform strings
  { key: 'series.closed_day_policy', type: 'text', label: 'On a closed day', value: 'skip', source: 'pack', default: 'skip', min: null, max: null, options: ['skip', 'allow'], can_edit: true },
  { key: 'report.section_due_days', type: 'int', label: 'Reports due after (days)', value: 3, source: 'pack', default: 3, min: 0, max: 30, options: [], can_edit: false },
  // G-PCL-30: a duration, counted in minutes (its `unit`)
  { key: 'occurrence.justify_window_minutes', type: 'int', label: 'Absences justified within', value: 10080, source: 'tenant', default: 4320, min: 60, max: 43200, options: [], can_edit: true, unit: 'minutes' },
  { key: 'modules.enabled', type: 'module_set', label: 'Modules', value: ['scheduling', 'reporting'], source: 'tenant', default: [], min: null, max: null, options: [], can_edit: true },
];

/**
 * The settings API in the order crates/kernel/src/settings.rs checks a change: access (403), every per-key refusal at
 * once (422), then the version (409 `record.stale`), then the writes. Token `reader` may view, not edit. With
 * `holdDry`, dry runs wait for `releaseDry()` and are checked when they answer (as one waiting on the row lock).
 */
async function mockSettings(page: Page, opts: { holdDry?: boolean } = {}) {
  const db = { version: 7, items: ITEMS() };
  const writes: { dry: boolean; body: any; status?: number }[] = [];
  let releaseDry!: () => void;
  const dryGate = new Promise<void>((ok) => (releaseDry = ok));
  const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  const view = (editor: boolean) => ({ version: db.version, items: db.items.map((i) => ({ ...i, can_edit: editor && i.can_edit })) });
  await page.route('**/v1/settings**', async (route) => {
    const req = route.request();
    const editor = !(req.headers()['authorization'] ?? '').endsWith(' reader');
    if (req.method() === 'GET') return json(route, 200, view(editor));
    const dry = new URL(req.url()).searchParams.get('dry_run') === 'true';
    const body = JSON.parse(req.postData() || '{}');
    const w: { dry: boolean; body: any; status?: number } = { dry, body };
    writes.push(w);
    if (dry && opts.holdDry) await dryGate;
    const answer = (status: number, b: unknown) => ((w.status = status), json(route, status, b));
    if (!editor) return answer(403, { code: 'access.denied', params: {} });
    const errors = [];
    for (const [key, v] of Object.entries<any>(body.values ?? {})) {
      const it = db.items.find((i) => i.key === key);
      if (!it) errors.push({ code: 'config.not_tenant_scoped', params: { key } });
      else if (it.type === 'int' && v !== null && (typeof v !== 'number' || !Number.isInteger(v))) errors.push({ code: 'config.bad_value', params: { key } });
      else if (it.type === 'int' && v !== null && ((it.min !== null && v < it.min) || (it.max !== null && v > it.max))) errors.push({ code: 'config.out_of_range', params: { key, min: it.min, max: it.max } });
      else if (it.type === 'text_list' && v !== null && !(Array.isArray(v) && v.every((x) => it.options.includes(x)))) errors.push({ code: 'config.bad_value', params: { key } });
      else if (it.type !== 'text_list' && it.options.length && v !== null && !it.options.includes(v)) errors.push({ code: 'config.bad_value', params: { key } });
    }
    if (errors.length) return answer(422, { code: errors[0].code, params: errors[0].params, errors });
    if (body.version !== db.version) return answer(409, { code: 'record.stale', params: { entity: 'settings', expected: String(body.version), current: String(db.version) } });
    if (dry) return answer(200, { ...view(editor), dry_run: true });
    for (const [key, v] of Object.entries<any>(body.values)) {
      const it = db.items.find((i) => i.key === key)!;
      it.value = v === null ? it.default : v;
      it.source = v === null ? 'pack' : 'tenant';
    }
    db.version++;
    return answer(200, view(editor));
  });
  return { db, writes, saves: () => writes.filter((w) => !w.dry), dries: () => writes.filter((w) => w.dry), releaseDry };
}

const open = (page: Page, role = 'coordinator', base = WEB, token = 't') => signIn(page, token).then(() => page.goto(`${base}/?tenant=oakridge-tutoring&roles=${role}&client=web-1&locale=en#/page.settings`));
const item = (page: Page, key: string) => page.locator(`[data-key="${key}"]`);

test('each key with its widget, its source, and read-only where the API says so', async ({ page }) => {
  await mockSettings(page);
  await open(page);
  const form = page.getByRole('form', { name: 'Agency settings' });
  await expect(form.getByLabel('Time zone')).toHaveValue('Europe/London');
  await expect(form.getByLabel('Late alert after (minutes)')).toHaveAttribute('type', 'number');
  await expect(form.getByLabel('Late alert after (minutes)')).toHaveValue('15');
  await expect(form.getByLabel('On a closed day')).toHaveValue('skip');
  await expect(item(page, 'calendar.closed_days').locator('input[type=date]')).toHaveCount(1);
  await expect(item(page, 'calendar.closed_days').locator('input[type=date]').first()).toHaveValue('2026-12-25');
  // where each value comes from
  await expect(item(page, 'tenant.time_zone')).toContainText('Set by the agency');
  await expect(item(page, 'tenant.time_zone')).toContainText('Default: UTC');
  await expect(item(page, 'occurrence.late_alert_minutes')).toContainText('Platform default');
  await expect(item(page, 'calendar.closed_days')).toContainText('Programme default');
  // can_edit false: shown, not editable
  await expect(form.getByLabel('Reports due after (days)')).toBeDisabled();
  await expect(item(page, 'report.section_due_days').getByRole('button')).toHaveCount(0);
  // a type with no widget is shown, not edited
  await expect(item(page, 'modules.enabled').locator('output')).toHaveText('scheduling, reporting');
  await expect(form.getByRole('button', { name: 'Save' })).toBeDisabled();
});

test('a value out of range is refused at its key while typing; the save carries the version read', async ({ page }) => {
  const { writes, saves } = await mockSettings(page);
  await open(page);
  const form = page.getByRole('form', { name: 'Agency settings' });
  const late = form.getByLabel('Late alert after (minutes)');
  await late.fill('500');
  await expect(item(page, 'occurrence.late_alert_minutes').getByRole('alert')).toHaveText('Late alert after (minutes) must be between 0 and 120.');
  await expect(late).toHaveAttribute('aria-invalid', 'true');
  // G-THEME-30: the refused field's border and label take the field.invalid tokens (the theme's danger colour)
  const tokenColour = (v: string) => page.evaluate((v) => { const e = document.createElement('i'); e.style.color = `var(${v})`; (document.querySelector('.app') ?? document.body).append(e); const c = getComputedStyle(e).color; e.remove(); return c; }, v);
  const invalidBorder = await tokenColour('--field-invalid-border');
  const invalidLabel = await tokenColour('--field-invalid-label');
  expect(invalidBorder).not.toBe('rgb(0, 0, 0)');
  await expect(late).toHaveCSS('border-top-color', invalidBorder);
  const lateLabel = item(page, 'occurrence.late_alert_minutes').locator('.ff-label');
  await expect(lateLabel).toHaveCSS('color', invalidLabel);
  expect(writes.every((w) => w.dry)).toBe(true);
  await late.fill('30');
  await expect(late).not.toHaveAttribute('aria-invalid', 'true');
  await expect(late).not.toHaveCSS('border-top-color', invalidBorder);
  await expect(lateLabel).not.toHaveCSS('color', invalidLabel);
  await expect(page.locator('form[data-node=settings]')).toHaveAttribute('data-preview', 'ok');
  await expect(item(page, 'occurrence.late_alert_minutes').getByRole('alert')).toHaveCount(0);
  await form.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves().length).toBe(1);
  expect(saves()[0].body).toEqual({ version: 7, values: { 'occurrence.late_alert_minutes': 30 } });
  await expect(form.locator('[data-notice]')).toHaveText('Saved.');
  await expect(item(page, 'occurrence.late_alert_minutes')).toContainText('Set by the agency');
  await expect(form.getByRole('button', { name: 'Save' })).toBeDisabled();
});

test('zone, dates, a choice and back to the default, saved in one write', async ({ page }) => {
  const { saves } = await mockSettings(page);
  await open(page);
  const form = page.getByRole('form', { name: 'Agency settings' });
  await form.getByLabel('Time zone').selectOption('Europe/Paris');
  const days = item(page, 'calendar.closed_days');
  await days.locator('[data-add]').click();
  await days.locator('input[type=date]').nth(1).fill('2027-01-01');
  await form.getByLabel('On a closed day').selectOption({ label: 'Allow a session on it' });
  await expect(item(page, 'tenant.time_zone')).toContainText('Changed, not saved');
  await item(page, 'tenant.time_zone').locator('[data-undo]').click();
  await expect(form.getByLabel('Time zone')).toHaveValue('Europe/London');
  await item(page, 'tenant.time_zone').locator('[data-reset]').click();
  await expect(item(page, 'tenant.time_zone').locator('output')).toHaveText('UTC');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves().length).toBe(1);
  expect(saves()[0].body).toEqual({
    version: 7,
    values: { 'calendar.closed_days': ['2026-12-25', '2027-01-01'], 'series.closed_day_policy': 'allow', 'tenant.time_zone': null },
  });
  await expect(item(page, 'tenant.time_zone')).toContainText('Programme default');
});

test('settings changed by someone else since they were read: read again, the change kept, saved on the new version', async ({ page }) => {
  const { db, saves } = await mockSettings(page);
  await open(page);
  const form = page.getByRole('form', { name: 'Agency settings' });
  await expect(form.getByLabel('Time zone')).toHaveValue('Europe/London');
  // another staff member saves meanwhile
  db.version = 8;
  db.items.find((i) => i.key === 'series.closed_day_policy')!.value = 'allow';
  await form.getByLabel('Late alert after (minutes)').fill('45');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(form.locator('[data-notice]')).toContainText('changed by someone else');
  await expect(form.getByLabel('On a closed day')).toHaveValue('allow'); // what is now stored
  await expect(form.getByLabel('Late alert after (minutes)')).toHaveValue('45'); // this person's change, kept
  await form.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves().filter((w) => w.body.version === 8).length).toBe(1);
  expect(saves().at(-1)!.body).toEqual({ version: 8, values: { 'occurrence.late_alert_minutes': 45 } });
  await expect(form.locator('[data-notice]')).toHaveText('Saved.');
});

test('the settings link is in the navigation for staff', async ({ page }) => {
  await mockSettings(page);
  await open(page, 'tutor');
  await expect(page.getByRole('form', { name: 'Agency settings' })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Settings' })).toHaveAttribute('aria-current', 'page');
});

test('under StrictMode (development React) the settings preview and save', async ({ page }) => {
  const { saves } = await mockSettings(page);
  await open(page, 'coordinator', DEV);
  const form = page.getByRole('form', { name: 'Agency settings' });
  await form.getByLabel('Late alert after (minutes)').fill('500', { timeout: 30_000 });
  await expect(item(page, 'occurrence.late_alert_minutes').getByRole('alert')).toBeVisible();
  await form.getByLabel('Late alert after (minutes)').fill('20');
  await expect(page.locator('form[data-node=settings]')).toHaveAttribute('data-preview', 'ok');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves().length).toBe(1);
  await expect(form.locator('[data-notice]')).toHaveText('Saved.');
});

test('a dry run held behind the save answers stale after it: the save stands, nothing is read again', async ({ page }) => {
  const { saves, dries, releaseDry, writes } = await mockSettings(page, { holdDry: true });
  await open(page);
  const form = page.getByRole('form', { name: 'Agency settings' });
  await form.getByLabel('Late alert after (minutes)').fill('30');
  await expect.poll(() => dries().length).toBe(1); // the preview is on its way, waiting on the lock
  await form.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves().length).toBe(1);
  await expect(form.locator('[data-notice]')).toHaveText('Saved.');
  releaseDry(); // it answers now, against the version the save moved: 409
  await expect.poll(() => dries()[0].status).toBe(409);
  await page.waitForTimeout(500);
  await expect(form.locator('[data-notice]')).toHaveText('Saved.');
  await expect(page.locator('form[data-node=settings]')).toHaveAttribute('data-preview', 'ok');
  expect(writes.length).toBe(2);
});

test('after a stale save, a key someone else changed shows the value now stored beside this person\'s', async ({ page }) => {
  const { db, saves } = await mockSettings(page);
  await open(page);
  const form = page.getByRole('form', { name: 'Agency settings' });
  await expect(form.getByLabel('Time zone')).toHaveValue('Europe/London');
  await form.getByLabel('Time zone').selectOption('Europe/Paris');
  await form.getByLabel('Late alert after (minutes)').fill('20');
  await form.getByLabel('On a closed day').selectOption('allow');
  // meanwhile another admin sets the zone to Berlin; the closed-day key is taken away from the agency, and the
  // late alert stops being editable
  db.version = 8;
  db.items.find((i) => i.key === 'tenant.time_zone')!.value = 'Europe/Berlin';
  db.items = db.items.filter((i) => i.key !== 'series.closed_day_policy');
  db.items.find((i) => i.key === 'occurrence.late_alert_minutes')!.can_edit = false;
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(form.locator('[data-notice]')).toContainText('changed by someone else');
  await expect(form.getByLabel('Time zone')).toHaveValue('Europe/Paris'); // this person's choice, still on top
  await expect(item(page, 'tenant.time_zone').locator('[data-moved]')).toHaveText('Changed by someone else: now Europe/Berlin');
  // keys the API would refuse on every save are dropped from the change
  await expect(form.getByLabel('Late alert after (minutes)')).toHaveValue('15');
  await expect(item(page, 'occurrence.late_alert_minutes')).not.toHaveAttribute('data-source', 'changed');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves().length).toBe(2);
  expect(saves()[1].body).toEqual({ version: 8, values: { 'tenant.time_zone': 'Europe/Paris' } });
  await expect(item(page, 'tenant.time_zone').locator('[data-moved]')).toHaveCount(0);
});

test('a double click saves once', async ({ page }) => {
  const { saves } = await mockSettings(page);
  await open(page);
  const form = page.getByRole('form', { name: 'Agency settings' });
  await form.getByLabel('Late alert after (minutes)').fill('25');
  await form.getByRole('button', { name: 'Save' }).dblclick();
  await expect(form.locator('[data-notice]')).toHaveText('Saved.');
  await page.waitForTimeout(300);
  expect(saves().length).toBe(1);
});

test('an emptied number is not sent; a fraction is refused by the API at its key', async ({ page }) => {
  const { writes } = await mockSettings(page);
  await open(page);
  const form = page.getByRole('form', { name: 'Agency settings' });
  const late = form.getByLabel('Late alert after (minutes)');
  await late.fill('');
  await page.waitForTimeout(600);
  expect(writes.length, 'nothing to preview').toBe(0);
  await expect(form.getByRole('button', { name: 'Save' })).toBeDisabled();
  await late.fill('2.5');
  await expect(item(page, 'occurrence.late_alert_minutes').getByRole('alert')).toHaveText('Late alert after (minutes): this value is not accepted.');
  expect(writes.every((w) => w.body.values['occurrence.late_alert_minutes'] !== '')).toBe(true);
});

test('a preview that finds the settings stale reads them again and previews afresh: the stale answer clears', async ({ page }) => {
  const { db, dries } = await mockSettings(page);
  await open(page);
  const form = page.getByRole('form', { name: 'Agency settings' });
  await expect(form.getByLabel('Time zone')).toHaveValue('Europe/London');
  db.version = 9;
  await form.getByLabel('Late alert after (minutes)').fill('35');
  await expect(form.locator('[data-notice]')).toContainText('changed by someone else');
  await expect.poll(() => dries().map((d) => d.status)).toEqual([409, 200]);
  expect(dries()[1].body.version).toBe(9);
  await expect(page.locator('form[data-node=settings]')).toHaveAttribute('data-preview', 'ok');
  await expect(form.getByRole('alert')).toHaveCount(0);
});

test('allowed values read as words; a person who may not edit sees every field disabled', async ({ page }) => {
  await mockSettings(page);
  await open(page, 'tutor', WEB, 'reader');
  const form = page.getByRole('form', { name: 'Agency settings' });
  await expect(form.getByLabel('On a closed day').locator('option:checked')).toHaveText('Skip the day');
  for (const l of ['Time zone', 'Late alert after (minutes)', 'On a closed day']) await expect(form.getByLabel(l)).toBeDisabled();
  await expect(form.locator('[data-reset]')).toHaveCount(0);
  await expect(form.getByRole('button', { name: 'Save' })).toBeDisabled();
});

// G-PCL-30: a duration setting reads and is entered in a unit people read; what is sent stays in the key's unit.
for (const width of [375, 768, 1440])
  test(`G-PCL-30 ${width}: A DURATION IN THE UNIT PEOPLE READ`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const { dries } = await mockSettings(page);
    await open(page);
    const it = item(page, 'occurrence.justify_window_minutes');
    const amount = page.getByRole('form', { name: 'Agency settings' }).getByLabel('Absences justified within', { exact: true });
    const unit = it.getByRole('combobox', { name: 'Unit: Absences justified within' });
    await expect(amount, 'G-PCL-30: 10080 MINUTES READ AS 7 DAYS').toHaveValue('7');
    await expect(unit).toHaveValue('days');
    await expect(unit.locator('option')).toHaveText(['minutes', 'hours', 'days']);
    await expect(it, 'G-PCL-30: THE DEFAULT IN THE UNIT PEOPLE READ').toContainText('Default: 3 days');
    // typed in days, sent in minutes
    await amount.fill('2');
    await expect.poll(() => dries().at(-1)?.body.values?.['occurrence.justify_window_minutes'], { message: 'G-PCL-30: SENT IN THE KEY\'S UNIT' }).toBe(2880);
    // the keyboard picks another unit: the amount stays, the value follows it
    await unit.focus();
    await unit.selectOption('hours');
    await expect.poll(() => dries().at(-1)?.body.values?.['occurrence.justify_window_minutes']).toBe(120);
    await expect(amount).toHaveValue('2');
    const o = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(o, `G-PCL-30: NO PAGE OVERFLOW at ${width}`).toBeLessThanOrEqual(0);
  });

// rev9 #258, 1: an amount typed a key at a time is sent as typed: "1.0" is not redrawn as "1" under the caret.
test('G-PCL-30: AN AMOUNT TYPED KEY BY KEY IS SENT AS TYPED', async ({ page }) => {
  const { dries } = await mockSettings(page);
  await open(page);
  const it = item(page, 'occurrence.justify_window_minutes');
  const amount = page.getByRole('form', { name: 'Agency settings' }).getByLabel('Absences justified within', { exact: true });
  await it.getByRole('combobox', { name: 'Unit: Absences justified within' }).selectOption('hours');
  for (const [typed, minutes] of [['1.05', 63], ['10.02', 601]] as const) {
    await amount.fill('');
    await amount.pressSequentially(typed, { delay: 40 });
    await expect(amount, 'G-PCL-30: AN AMOUNT TYPED KEY BY KEY IS SENT AS TYPED').toHaveValue(typed);
    await expect.poll(() => dries().at(-1)?.body.values?.['occurrence.justify_window_minutes'], { message: 'G-PCL-30: AN AMOUNT TYPED KEY BY KEY IS SENT AS TYPED' }).toBe(minutes);
  }
});

// rev9 #258, 2: a value that comes back other than by this field (Undo) is read in the unit it reads best in again.
test('G-PCL-30: UNDO DRAWS THE VALUE IN ITS OWN UNIT AGAIN', async ({ page }) => {
  const { dries } = await mockSettings(page);
  await open(page);
  const it = item(page, 'occurrence.justify_window_minutes');
  const amount = page.getByRole('form', { name: 'Agency settings' }).getByLabel('Absences justified within', { exact: true });
  const unit = it.getByRole('combobox', { name: 'Unit: Absences justified within' });
  await unit.selectOption('hours');
  await expect.poll(() => dries().at(-1)?.body.values?.['occurrence.justify_window_minutes']).toBe(420);
  await it.locator('[data-undo]').click();
  await expect(unit, 'G-PCL-30: UNDO DRAWS THE VALUE IN ITS OWN UNIT AGAIN').toHaveValue('days');
  await expect(amount, 'G-PCL-30: UNDO DRAWS THE VALUE IN ITS OWN UNIT AGAIN').toHaveValue('7');
  // and the unit picked next works from the stored value, not a stale amount
  await unit.selectOption('days');
  await amount.fill('3');
  await expect.poll(() => dries().at(-1)?.body.values?.['occurrence.justify_window_minutes']).toBe(4320);
});

test('a setting of several choices: each a box in words, all the chosen ones ticked, and the list sent whole', async ({ page }) => {
  const { db, saves } = await mockSettings(page);
  const list = (key: string, label: string, value: string[], options: string[]) => db.items.push({ key, type: 'text_list', label, value, source: 'platform', default: value, min: null, max: null, options, can_edit: true });
  list('assignment.rules', 'Who works with whom', ['usual_pair', 'even_load'], ['usual_pair', 'frequent_pair', 'even_load']);
  list('occurrence.may_plan', 'Who may plan', ['manager:meeting:remote'], ['coordinator', 'manager', 'tutor'].flatMap((r) => ['tutorial', 'meeting'].flatMap((k) => ['in_person', 'remote'].map((m) => `${r}:${k}:${m}`))));
  await open(page);
  const rules = page.getByRole('group', { name: 'Who works with whom' });
  await expect(rules.getByRole('checkbox', { name: 'The usual pair' }), 'EVERY CHOSEN VALUE IS TICKED').toBeChecked();
  await expect(rules.getByRole('checkbox', { name: 'Even share' }), 'EVERY CHOSEN VALUE IS TICKED').toBeChecked();
  await expect(rules.getByRole('checkbox', { name: 'Pairs that often work together' })).not.toBeChecked();
  await rules.getByRole('checkbox', { name: 'Pairs that often work together' }).check();
  await expect(rules.locator('[data-order]')).toHaveText('In this order: The usual pair, Even share, Pairs that often work together');
  // many choices are folded under what is chosen
  const plan = page.getByRole('group', { name: 'Who may plan' });
  await expect(plan.getByRole('checkbox').first()).toBeHidden();
  await plan.getByText('Manager · Meeting · Remote').first().click();
  await expect(plan.getByRole('checkbox', { name: 'Manager · Meeting · Remote' })).toBeChecked();
  await page.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves()[0]?.body.values, 'THE LIST IS SENT WHOLE').toEqual({ 'assignment.rules': ['usual_pair', 'even_load', 'frequent_pair'] });
});
