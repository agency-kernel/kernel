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
