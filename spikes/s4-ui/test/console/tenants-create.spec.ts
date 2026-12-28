// The platform's agencies page: a platform admin adds an agency (POST /v1/platform/tenants) and hands on the
// invitation of its first administrator. The product build against mocked endpoints: the seeded server signs no
// operator token yet.
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const NORTH = { id: '00000000-0000-4000-8000-00000000a001', name: 'Served North', environment: 'production', placement: 'shared', suspended: false, suspended_at: null };
const EAST = { id: '00000000-0000-4000-8000-00000000a009', name: 'Served East', environment: 'staging', placement: 'shared', suspended: false, suspended_at: null };
const team = (role: string) => ({ items: [{ id: 'op', email: 'ops@example.test', role, created_at: '2026-11-02T09:00:00Z', you: true }] });
type Post = { body: unknown; auth?: string; tenant?: string };

/** The list, the team with the asker in `role`, and the create route answering `answer`. */
async function serve(page: Page, role: string, answer: () => { status: number; json: unknown }) {
  const posts: Post[] = [];
  await page.route('**/v1/platform/tenants', async (r) => {
    if (r.request().method() !== 'POST') return r.fulfill({ json: { items: [NORTH] } });
    posts.push({ body: r.request().postDataJSON(), auth: r.request().headers().authorization, tenant: r.request().headers()['x-tenant'] });
    await new Promise((res) => setTimeout(res, 300));
    const a = answer();
    await r.fulfill({ status: a.status, json: a.json });
  });
  await page.route('**/v1/platform/operators**', (r) => r.fulfill({ json: team(role) }));
  return posts;
}
const made = () => ({ status: 201, json: { tenant: EAST, invitation: { id: 'inv-0001', expires_at: '2026-12-25T19:00:00Z' } } });
const add = (page: Page) => page.locator('[data-add-agency]');

async function fill(page: Page) {
  await add(page).getByRole('button', { name: 'Add an agency' }).click();
  await add(page).getByLabel('Name').fill('  Served East ');
  await add(page).getByLabel('Environment').selectOption('staging');
  await add(page).getByLabel("Its first administrator's email").fill('first@example.test');
  await add(page).getByLabel('Reason').fill('New contract');
}

test('a platform admin adds an agency: one POST, for no agency; it joins the list and the invitation is shown to hand on', async ({ page }) => {
  const posts = await serve(page, 'platform_admin', made);
  await open(page, LIVE, '#/platform/agencies', 1280);
  await add(page).getByRole('button', { name: 'Add an agency' }).click();
  const confirm = add(page).getByRole('button', { name: 'Add the agency' });
  // every field first
  await expect(confirm).toBeDisabled();
  await add(page).getByRole('button', { name: 'Cancel' }).click();
  await fill(page);
  await confirm.click();
  await expect(add(page).getByRole('status')).toContainText('Served East is added.');
  await expect(add(page).getByRole('status')).toContainText('Hand these to first@example.test');
  await expect(add(page).getByRole('status')).toContainText('inv-0001');
  await expect(add(page).getByRole('status')).toContainText(EAST.id);
  await expect(add(page).getByRole('status')).toContainText('Dec 25, 2026, 7:00 PM UTC');
  await expect(page.locator(`tr[data-tenant="${EAST.id}"]`)).toContainText('Served East');
  await expect(page.locator(`tr[data-tenant="${EAST.id}"]`)).toContainText('Staging');
  expect(posts).toEqual([{ body: { name: 'Served East', environment: 'staging', admin_email: 'first@example.test', reason: 'New contract' }, auth: 'Bearer test-token', tenant: undefined }]);
});

test('the invitation stays until the next agency is added: there and back, the form opened again, or the page left while it is sent', async ({ page }) => {
  await serve(page, 'platform_admin', made);
  await open(page, LIVE, '#/platform/agencies', 1280);
  await fill(page);
  await add(page).getByRole('button', { name: 'Add the agency' }).click();
  // left while it is sent, and back
  await page.goto(`${LIVE}#/platform/limits`);
  await page.goto(`${LIVE}#/platform/agencies`);
  await expect(add(page).getByRole('status')).toContainText('inv-0001');
  await expect(add(page).getByRole('status')).toContainText('It is shown only here, until the next agency is added: copy it now.');
  // the agency opened, and back
  await page.locator(`tr[data-tenant="${EAST.id}"]`).getByRole('link', { name: 'Served East' }).click();
  await page.goBack();
  await expect(add(page).getByRole('status')).toContainText('inv-0001');
  // the form opened again and closed
  await add(page).getByRole('button', { name: 'Add an agency' }).click();
  await add(page).getByRole('button', { name: 'Cancel' }).click();
  await expect(add(page).getByRole('status')).toContainText('inv-0001');
});

test('two clicks on the confirm button add one agency', async ({ page }) => {
  const posts = await serve(page, 'platform_admin', made);
  await open(page, LIVE, '#/platform/agencies', 1280);
  await fill(page);
  await add(page).getByRole('button', { name: 'Add the agency' }).evaluate((b: HTMLButtonElement) => { b.click(); b.click(); });
  await expect(add(page).getByRole('status')).toContainText('Served East is added.');
  expect(posts).toHaveLength(1);
});

test('a refused agency says why, keeps what was typed, and joins no list', async ({ page }) => {
  await serve(page, 'platform_admin', () => ({ status: 409, json: { code: 'platform.tenant_exists', params: {}, status: 409 } }));
  await open(page, LIVE, '#/platform/agencies', 1280);
  await fill(page);
  await add(page).getByRole('button', { name: 'Add the agency' }).click();
  await expect(add(page).getByRole('alert')).toHaveText('the server refused it (platform.tenant_exists).');
  await expect(add(page).getByLabel('Name')).toHaveValue('  Served East ');
  await expect(page.locator('tr[data-tenant]')).toHaveCount(1);
});

for (const role of ['support', 'read_only'])
  test(`${role} is offered no way to add an agency`, async ({ page }) => {
    await serve(page, role, made);
    await open(page, LIVE, '#/platform/agencies', 1280);
    await expect(page.locator(`tr[data-tenant="${NORTH.id}"]`)).toBeVisible();
    await expect(add(page)).toHaveCount(0);
  });

test('the fixtures build adds the shown row only, says no invitation is made, and asks no server', async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (r) => { if (new URL(r.url()).pathname.startsWith('/v1/')) asked.push(r.url()); });
  await open(page, FIXTURES, '#/platform/agencies', 1280);
  await fill(page);
  await add(page).getByRole('button', { name: 'Add the agency' }).click();
  await expect(add(page).getByRole('status')).toContainText('In the fixtures build, no invitation is made.');
  await expect(page.locator('tr[data-tenant]').filter({ hasText: 'Served East' })).toHaveCount(1);
  expect(asked).toEqual([]);
});

// seven of the settings a local run of the seeded server answers: the colours and a list of pairs are not edited here
const FIRST = { items: [
  {key: "occurrence.late_alert_minutes", type: "int", label: "Time after the start before a late provider is reported", value: 5, min: 0, max: 120, options: [], pairs: false, unit: "minutes", format: null, member_of: null},
  {key: "occurrence.within_commitment", type: "bool", label: "Sessions are planned within the commitment dates of the tutor and the pair only", value: true, min: null, max: null, options: [], pairs: false, unit: null, format: null, member_of: null},
  {key: "messaging.quiet_hours_start", type: "time_of_day", label: "Start of quiet hours, HH:MM in the tenant's time zone", value: "21:00", min: null, max: null, options: [], pairs: false, unit: null, format: null, member_of: null},
  {key: "occurrence.missing_alerts", type: "text_list", label: "Who is reported when they have not joined, or are late", value: ["pupil", "provider"], min: null, max: null, options: ["pupil", "provider"], pairs: false, unit: null, format: null, member_of: null},
  {key: "calendar.closed_days", type: "date_list", label: "Closed days (holidays) of this unit, added to those it inherits", value: [], min: null, max: 400, options: [], pairs: false, unit: null, format: null, member_of: null},
  {key: "brand.palette", type: "palette", label: "The agency's own colours", value: {}, min: null, max: null, options: [], pairs: false, unit: null, format: null, member_of: null},
  {key: "training.groups", type: "text_list", label: "Group of each mode on the training platform", value: [], min: null, max: 100, options: ["in_person", "remote"], pairs: true, unit: null, format: null, member_of: null}
] };
type Asked = { auth?: string; tenant?: string };
async function first(page: Page, answer: { status: number; json: unknown }) {
  const asked: Asked[] = [];
  await page.route('**/v1/platform/tenant-settings**', (r) => {
    asked.push({ auth: r.request().headers().authorization, tenant: r.request().headers()['x-tenant'] });
    return r.fulfill(answer);
  });
  return asked;
}
const starts = (page: Page) => add(page).locator('[data-first-settings]');
const label = (i: number) => FIRST.items[i]!.label;

test('a new agency starts with what was changed in the form, and only that: a value changed back is not sent', async ({ page }) => {
  const posts = await serve(page, 'platform_admin', made);
  const asked = await first(page, { status: 200, json: FIRST });
  await open(page, LIVE, '#/platform/agencies', 1280);
  await fill(page);
  await starts(page).getByText('What it starts with').click();
  const late = starts(page).getByLabel(label(0), { exact: true });
  await expect(late, 'THE VALUE IT WOULD READ IS NOT SHOWN').toHaveValue('5');
  await late.fill('10');
  const within = starts(page).getByRole('checkbox', { name: label(1) });
  await within.uncheck();
  await expect(starts(page).locator('summary')).toHaveText('What it starts with: 2 changed');
  await within.check();
  await expect(starts(page).locator('summary'), 'A VALUE CHANGED BACK STILL COUNTS AS CHANGED').toHaveText('What it starts with: 1 changed');
  // a list of choices: one box each, as on Settings
  const list = starts(page).getByRole('group', { name: label(3) });
  await expect(list.getByRole('checkbox'), 'A LIST OF CHOICES IS NOT EDITED HERE').toHaveCount(2);
  await list.getByRole('checkbox', { name: 'provider' }).uncheck();
  await expect(starts(page).locator('summary')).toHaveText('What it starts with: 2 changed');
  // the colours: their value, set later on the agency's own pages
  const colours = starts(page).locator('[data-setting="brand.palette"]');
  await expect(colours).toContainText('· Set on its own pages once it is added');
  await expect(colours.locator('input, select')).toHaveCount(0);
  // a list of pairs (`choice=name`): a box per choice would drop its names
  const pairs = starts(page).locator('[data-setting="training.groups"]');
  await expect(pairs, 'A LIST OF PAIRS GETS BOXES').toContainText('Set on its own pages once it is added');
  await expect(pairs.locator('input, select')).toHaveCount(0);
  // by its words, which its key does not hold
  await starts(page).getByLabel('Find a setting').fill('Late provider');
  await expect(starts(page).locator('[data-setting]'), 'A SETTING IS NOT FOUND BY ITS LABEL').toHaveCount(1);
  await expect(starts(page).locator('[data-setting]')).toHaveAttribute('data-setting', 'occurrence.late_alert_minutes');
  await starts(page).getByLabel('Find a setting').fill('QUIET');
  await expect(starts(page).locator('[data-setting]')).toHaveCount(1);
  await add(page).getByRole('button', { name: 'Add the agency' }).click();
  await expect(add(page).getByRole('status')).toContainText('Served East is added.');
  const body = { name: 'Served East', environment: 'staging', admin_email: 'first@example.test', reason: 'New contract', settings: { 'occurrence.late_alert_minutes': 10, 'occurrence.missing_alerts': ['pupil'] } };
  expect(posts.map((p) => p.body)).toEqual([body]);
  expect(asked[0], 'THE LIST IS ASKED FOR AN AGENCY').toEqual({ auth: 'Bearer test-token', tenant: undefined });
});

test("changed, then back to the platform's: nothing sent; the next agency starts from none changed", async ({ page }) => {
  const posts = await serve(page, 'platform_admin', made);
  await first(page, { status: 200, json: FIRST });
  await open(page, LIVE, '#/platform/agencies', 1280);
  await fill(page);
  await starts(page).getByText('What it starts with').click();
  const quiet = starts(page).getByLabel(label(2), { exact: true });
  await quiet.fill('22:30');
  await expect(quiet, "THE FIELD SHOWS THE PLATFORM'S VALUE, NOT THE ONE CHOSEN").toHaveValue('22:30');
  await starts(page).getByRole('button', { name: `${label(2)}: back to the platform's` }).click();
  await expect(quiet).toHaveValue('21:00');
  await starts(page).getByLabel(label(0), { exact: true }).fill('7');
  await add(page).getByRole('button', { name: 'Add the agency' }).click();
  await expect(add(page).getByRole('status')).toContainText('Served East is added.');
  expect(posts[0]!.body).toEqual(expect.objectContaining({ settings: { 'occurrence.late_alert_minutes': 7 } }));
  await fill(page);
  await expect(starts(page).locator('summary'), "THE LAST AGENCY'S SETTINGS ARE SENT AGAIN").toHaveText('What it starts with');
});

for (const [why, answer, shown] of [
  ['not on this server (404)', { status: 404, json: { code: 'not_found' } }, "Not connected: the agency starts with the platform's settings."],
  ['refused (500)', { status: 500, json: {} }, "The settings could not be read: the agency starts with the platform's."],
] as const) {
  test(`the settings ${why}: it says so, shows none, and the agency is added without them`, async ({ page }) => {
    const posts = await serve(page, 'platform_admin', made);
    await first(page, answer);
    await open(page, LIVE, '#/platform/agencies', 1280);
    await fill(page);
    await starts(page).getByText('What it starts with').click();
    await expect(starts(page)).toContainText(shown);
    await expect(starts(page).locator('[data-setting]')).toHaveCount(0);
    await add(page).getByRole('button', { name: 'Add the agency' }).click();
    await expect(add(page).getByRole('status')).toContainText('Served East is added.');
    expect('settings' in (posts[0]!.body as object), 'SETTINGS SENT THAT WERE NEVER READ').toBe(false);
  });
}

test("fixtures build: the form lists the fixture's settings", async ({ page }) => {
  await open(page, FIXTURES, '#/platform/agencies', 1280);
  await add(page).getByRole('button', { name: 'Add an agency' }).click();
  await starts(page).getByText('What it starts with').click();
  await expect(starts(page).getByLabel(label(0), { exact: true })).toHaveValue('5');
});

test('Enter in the search, or to add a day, does not add the agency: none can be taken back', async ({ page }) => {
  const posts = await serve(page, 'platform_admin', made);
  await first(page, { status: 200, json: FIRST });
  await open(page, LIVE, '#/platform/agencies', 1280);
  await fill(page);
  await starts(page).getByText('What it starts with').click();
  await starts(page).getByLabel('Find a setting').fill('closed');
  await starts(page).getByLabel('Find a setting').press('Enter');
  const days = starts(page).locator('[data-setting="calendar.closed_days"]');
  await days.locator('input[type="date"]').fill('2027-01-04');
  await days.locator('input[type="date"]').press('Enter');
  // the day is added, as on the Settings page
  await expect(days.getByRole('listitem')).toHaveText(['2027-01-04×']);
  await page.waitForTimeout(500);
  expect(posts, 'ENTER IN THE PICKER ADDED THE AGENCY').toEqual([]);
  await add(page).getByRole('button', { name: 'Add the agency' }).click();
  await expect(add(page).getByRole('status')).toContainText('Served East is added.');
  expect(posts[0]!.body).toEqual(expect.objectContaining({ settings: { 'calendar.closed_days': ['2027-01-04'] } }));
});

test('a number emptied is not sent as the one before it; the way back from one out of range shows the value it reads', async ({ page }) => {
  const posts = await serve(page, 'platform_admin', made);
  await first(page, { status: 200, json: FIRST });
  await open(page, LIVE, '#/platform/agencies', 1280);
  await fill(page);
  await starts(page).getByText('What it starts with').click();
  const late = starts(page).getByLabel(label(0), { exact: true });
  await late.fill('7');
  await late.fill('');
  await add(page).getByRole('button', { name: 'Add the agency' }).click();
  await page.waitForTimeout(500);
  expect(posts, 'A BLANK FIELD SENT THE NUMBER TYPED BEFORE').toEqual([]);
  await late.fill('999');
  const row = starts(page).locator('[data-setting="occurrence.late_alert_minutes"]');
  await expect(row.getByRole('alert')).toBeVisible();
  await row.getByRole('button', { name: `${label(0)}: back to the platform's` }).click();
  await expect(late, 'THE WAY BACK LEFT THE NUMBER OUT OF RANGE SHOWN').toHaveValue('5');
  await expect(row.getByRole('alert')).toHaveCount(0);
});

test('a setting the server refuses is named by its label', async ({ page }) => {
  // the answer a local run of the seeded server gives for 999 minutes
  const params = { key: 'occurrence.late_alert_minutes', max: 120, min: 0 };
  const no = { code: 'config.out_of_range', params, status: 422, errors: [{ code: 'config.out_of_range', params, status: 422 }] };
  await serve(page, 'platform_admin', () => ({ status: 422, json: no }));
  await first(page, { status: 200, json: FIRST });
  await open(page, LIVE, '#/platform/agencies', 1280);
  await fill(page);
  await starts(page).getByText('What it starts with').click();
  await starts(page).getByLabel(label(0), { exact: true }).fill('100');
  await add(page).getByRole('button', { name: 'Add the agency' }).click();
  await expect(add(page).getByRole('alert')).toHaveText(`${label(0)}: the server refused it (config.out_of_range).`);
});

for (const [what, typed] of [['emptied', ''], ['out of range', '999']] as const) {
  test(`a number ${what} with the section closed: Add opens it on that field, and nothing is sent`, async ({ page }) => {
    const posts = await serve(page, 'platform_admin', made);
    await first(page, { status: 200, json: FIRST });
    await open(page, LIVE, '#/platform/agencies', 1280);
    await fill(page);
    await starts(page).getByText('What it starts with').click();
    const late = starts(page).getByLabel(label(0), { exact: true });
    await late.fill('7');
    await late.fill(typed);
    await starts(page).locator('summary').click();
    await expect(starts(page), 'THE SECTION DID NOT CLOSE').not.toHaveAttribute('open', '');
    await add(page).getByRole('button', { name: 'Add the agency' }).click();
    await expect(starts(page), 'A DEAD BUTTON: THE REFUSED FIELD STAYS HIDDEN').toHaveAttribute('open', '');
    await expect(late).toBeFocused();
    await page.waitForTimeout(300);
    expect(posts).toEqual([]);
  });
}
