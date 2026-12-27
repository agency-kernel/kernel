// G-PCW-40 (k-bulk-action-form): a bulk action that asks. Cancelling picked sessions asks a reason once, from the
// command's own options, and sends it with every picked row next to the action's fixed values; an update sends its
// fields with each row's version as it was picked. oakridge's pages get the bar in the compiled bundle; the records
// API is mocked (the server judges each item as the single write).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const id = (n: number) => `00000000-0000-4000-8000-00000000b00${n}`;
// a session's row is named by its start: one day each
const SESSIONS = ['Maths', 'Physics', 'French'].map((title, i) => ({ id: id(i + 1), version: 10 + i, title, status: 'planned', starts_at: `2027-01-1${i + 1}T09:00:00Z`, ends_at: `2027-01-1${i + 1}T10:00:00Z`, time_zone: 'UTC' }));
const LEARNERS = ['Adams', 'Brown'].map((last_name, i) => ({ id: id(i + 5), version: 4 + i, last_name, first_name: 'Sam', level: 'middle', status: 'active' }));
const REASONS = [
  { value: 'site_closed', label: 'Site closed' },
  { value: 'other', label: 'Other' },
];
const CANCEL = { command: 'occurrence.cancel', label: 'Cancel', ask: [{ field: 'reason', required: true }], values: { detail: 'Holidays' } };
const LEVEL = { update: true, label: 'Set the level', ask: [{ field: 'level', required: true }] };
// G-PCW-50: a reference asked with the form's ref-picker of its target
const SITE = { update: true, label: 'Move to a site', ask: [{ field: 'site_id', required: true, picker: { query: 'q.org_units.list' } }] };
const SITES = [{ id: 's7', name: 'North campus', display_name: 'North campus', can: {} }];

async function setUp(page: Page, route: string, action: any, role = 'manager') {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages[route].layout.children.unshift({ type: 'block', id: 'bar', block: 'bulk-bar@1', props: { targets: ['list'], actions: [action] } });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (r) => {
    const parts = new URL(r.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(r, 200, compileScreen(bundle, { roles: [role], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (r) => json(r, 200, data));
  const sent: { command: string; items: unknown }[] = [];
  await page.route('**/v1/**', async (r) => {
    const [, kind, entity, x] = new URL(r.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(r, 404, {});
      const m: any = meta(entity);
      // the cancel command's reason, as the server serves a command's inputs
      if (entity === 'occurrence') m.commands.cancel.inputs = [{ name: 'reason', type: 'text', label: 'Reason', required: false, options: REASONS }];
      return json(r, 200, m);
    }
    if (kind === 'views') return json(r, 200, { items: [] });
    if (kind === 'bulk' && r.request().method() === 'POST') {
      const items = r.request().postDataJSON().items;
      sent.push({ command: x, items });
      const results = items.map((it: any, i: number) => ({ item: i, id: it.id, outcome: 'ok' }));
      return json(r, 200, { id: 'job-1', entity, command: x, state: 'done', total: items.length, processed: items.length, results });
    }
    if (kind === 'records' && !x) return json(r, 200, { items: entity === 'occurrence' ? SESSIONS : entity === 'learner' ? LEARNERS : entity === 'org_unit' ? SITES : [], total: 3, can: {} });
    return json(r, 404, { code: 'record.not_found' });
  });
  return sent;
}

async function open(page: Page, base: string, route: string, role = 'manager') {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await page.setViewportSize({ width: 1400, height: 900 });
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=${role}&client=web-1&locale=en#/${route}`);
  return errors;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`${name}: an action asks a reason once and sends it with every picked row`, async ({ page }) => {
    // sessions are the coordinators' (fixture cedar)
    const sent = await setUp(page, 'page.sessions', CANCEL, 'coordinator');
    const errors = await open(page, base, 'page.sessions', 'coordinator');
    // the web names a row by its formatted start, native by its stored one
    const pick = (day: number) => page.getByRole('checkbox', { name: new RegExp(`^Select (.*Jan ${day}|2027-01-${day})`) });
    await pick(11).click();
    await pick(13).click();
    const bar = page.getByRole('region', { name: 'Selected rows' });
    await bar.getByRole('button', { name: 'Cancel' }).click();
    const go = bar.getByRole('button', { name: 'Cancel' });
    if (name === 'web') {
      await expect(go, 'BULK FORM: SENT BEFORE THE REQUIRED REASON').toBeDisabled();
      await bar.getByRole('combobox').selectOption('site_closed');
    } else await bar.getByRole('button', { name: 'Site closed' }).click();
    await go.click();
    await expect
      .poll(() => sent, { message: 'BULK FORM: THE REASON IS NOT SENT WITH EVERY PICKED ROW' })
      .toEqual([{ command: 'cancel', items: [SESSIONS[0], SESSIONS[2]].map((s) => ({ id: s.id, inputs: { detail: 'Holidays', reason: 'site_closed' } })) }]);
    await expect(bar.getByText('2 succeeded, 0 refused')).toBeVisible();
    expect(errors).toEqual([]);
  });
}

test('web: an update sends its fields with each row as it was picked', async ({ page }) => {
  const sent = await setUp(page, 'page.learners', LEVEL);
  const errors = await open(page, WEB, 'page.learners');
  await page.getByRole('checkbox', { name: 'Select the rows on this page' }).click();
  const bar = page.getByRole('region', { name: 'Selected rows' });
  await bar.getByRole('button', { name: 'Set the level' }).click();
  await bar.getByRole('combobox').selectOption('high');
  await bar.getByRole('button', { name: 'Set the level' }).click();
  await expect
    .poll(() => sent, { message: 'BULK UPDATE: A ROW IS SENT WITHOUT ITS VERSION' })
    .toEqual([{ command: 'update', items: LEARNERS.map((l) => ({ id: l.id, fields: { level: 'high', version: l.version } })) }]);
  expect(errors).toEqual([]);
});

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`${name}: a reference is asked with its picker and sent as the picked id`, async ({ page }) => {
    const sent = await setUp(page, 'page.learners', SITE);
    const errors = await open(page, base, 'page.learners');
    await page.getByRole('checkbox', { name: 'Select the rows on this page' }).click();
    const bar = page.getByRole('region', { name: 'Selected rows' });
    await bar.getByRole('button', { name: 'Move to a site' }).click();
    const site = bar.getByRole('combobox', { name: /Site/ });
    await expect(site, `BULK PICKER ${name.toUpperCase()}: THE REFERENCE HAS NO PICKER`).toBeVisible();
    await site.click();
    await page.getByRole('option', { name: 'North campus' }).click();
    await expect(site).toHaveValue('North campus');
    await bar.getByRole('button', { name: 'Move to a site' }).click();
    await expect
      .poll(() => sent, { message: 'BULK PICKER: THE PICKED ID IS NOT SENT' })
      .toEqual([{ command: 'update', items: LEARNERS.map((l) => ({ id: l.id, fields: { site_id: 's7', version: l.version } })) }]);
    expect(errors).toEqual([]);
  });

// k-bulk-picker-r2: Enter in the picker's search box searches; it never sends the action with the pick before it
test('web: Enter in a bulk picker search sends nothing', async ({ page }) => {
  const sent = await setUp(page, 'page.learners', SITE);
  const errors = await open(page, WEB, 'page.learners');
  await page.getByRole('checkbox', { name: 'Select the rows on this page' }).click();
  const bar = page.getByRole('region', { name: 'Selected rows' });
  await bar.getByRole('button', { name: 'Move to a site' }).click();
  const site = bar.getByRole('combobox', { name: /Site/ });
  await site.click();
  await page.getByRole('option', { name: 'North campus' }).click();
  await site.click();
  await site.press('n');
  await site.press('Enter');
  await page.waitForTimeout(300);
  expect(sent, 'BULK PICKER ENTER: ENTER IN THE SEARCH SENT THE ACTION').toEqual([]);
  await expect(bar.getByRole('button', { name: 'Move to a site' })).toBeVisible();
  expect(errors).toEqual([]);
});
