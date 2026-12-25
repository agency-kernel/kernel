import { expect, test } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const at = '#/platform/support';
const team = (page: import('@playwright/test').Page) => page.locator('[data-section="team"]');

test('the team: each operator, their role by name (never rights the server does not grant), the one signed in marked', async ({ page }) => {
  await open(page, FIXTURES, at, 1280);
  // the page opens on the team, the one part with its endpoint
  await expect(page.getByRole('button', { name: 'Team' })).toHaveAttribute('aria-pressed', 'true');
  const rows = team(page).locator('tbody tr');
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(0).locator('th')).toHaveText('ops@example.test (you)');
  await expect(rows.nth(0)).toHaveAttribute('aria-current', 'true');
  await expect(rows.nth(1)).not.toHaveAttribute('aria-current', 'true');
  await expect(rows.locator('td:nth-child(2)')).toHaveText(['Platform administrator', 'Support', 'Read only']);
  await expect(rows.nth(0).locator('td:nth-child(3)')).toHaveText('Nov 2, 2026');
  // nothing the endpoint does not give: no second sign-in step, no last sign-in
  await expect(team(page).locator('thead th')).toHaveText(['Who', 'Role', 'Added']);
  // no word that grants: an administrator still needs a support grant to see an agency's records
  await expect(team(page)).not.toContainText(/Everything|See setups|See only/);
  await expect(team(page)).toContainText('Seeing an agency’s records always needs a support grant.');
  // inviting waits for its endpoint
  await expect(team(page).getByRole('button', { name: 'Invite someone' })).toBeDisabled();
  await expect(team(page)).toContainText('Inviting and removing someone is not connected yet.');
});

test('a role the console has no words for reads "Another role", its name under Details', async ({ page }) => {
  await page.route('**/assets/platform-operators-*.js', (r) =>
    r.fulfill({ contentType: 'text/javascript', body: `export default ${JSON.stringify({ items: [{ id: 'o-9', email: 'new@example.test', role: 'billing', created_at: '2026-12-20T10:00:00Z', you: false }] })};` }),
  );
  await open(page, FIXTURES, at, 1280);
  const cell = team(page).locator('tbody tr td:nth-child(2)');
  await expect(cell).toContainText('Another role');
  await expect(cell.locator('details.support')).toContainText('billing');
});

test('support access and activity are both connected', async ({ page }) => {
  await open(page, FIXTURES, at, 1280);
  await page.getByRole('button', { name: 'Support access' }).click();
  await expect(page.locator('[data-section="support-access"]')).toBeVisible();
  await expect(page.locator('[data-state="not-connected"]')).toHaveCount(0);
  await expect(team(page)).toHaveCount(0);
  await page.getByRole('button', { name: 'Activity' }).click();
  await expect(page.locator('[data-state="not-connected"]')).toHaveCount(0);
  await expect(page.locator('[data-section="activity"]')).toBeVisible();
});

test('in French', async ({ page }) => {
  await open(page, FIXTURES, at, 1280, '?locale=fr');
  await expect(team(page).getByRole('heading')).toHaveText('Les personnes qui gèrent la plateforme');
  await expect(team(page).locator('tbody tr').nth(0).locator('th')).toHaveText('ops@example.test (vous)');
  await expect(team(page).locator('tbody td:nth-child(2)')).toHaveText(['Administrateur de la plateforme', 'Assistance', 'Lecture seule']);
});

test('product build: the team comes from GET /v1/platform/operators, with the token and no agency', async ({ page }) => {
  const asked: { auth?: string; tenant?: string }[] = [];
  await page.route('**/v1/platform/operators*', (r) => {
    const h = r.request().headers();
    asked.push({ auth: h.authorization, tenant: h['x-tenant'] });
    return r.fulfill({ json: { items: [{ id: 'o-1', email: 'lead@example.test', role: 'support', created_at: '2026-12-01T10:00:00Z', you: true }] } });
  });
  await open(page, LIVE, at, 1280);
  await expect(team(page).locator('tbody tr th')).toHaveText('lead@example.test (you)');
  expect(asked[0]).toEqual({ auth: 'Bearer test-token', tenant: undefined });
});

test('product build: a refused token shows the error, never a list', async ({ page }) => {
  await page.route('**/v1/platform/operators*', (r) => r.fulfill({ status: 403, json: { reason: 'auth.forbidden' } }));
  await open(page, LIVE, at, 1280);
  await expect(team(page).getByRole('alert')).toHaveText("Your role can't see this.");
  await expect(team(page).locator('tbody tr')).toHaveCount(0);
});

for (const width of WIDTHS) {
  test(`the team fits at ${width}px`, async ({ page }) => {
    await open(page, FIXTURES, at, width);
    await expect(team(page).locator('tbody tr')).toHaveCount(3);
    expect(await noSidewaysScroll(page)).toBe(true);
  });
}
