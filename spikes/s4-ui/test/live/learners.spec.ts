// The learner module of two agencies, rendered from config by the web renderer, against the real kernel API.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { signIn } from '../sign-in';

type Seeded = Record<string, { tokens: Record<string, string>; ids: Record<string, string> }>;
const seeded = (): Seeded => JSON.parse(readFileSync(new URL('../../out/seeded.json', import.meta.url), 'utf8'));
const SOUTH = ['Brook', 'Ali', 'Haddad', 'Sato', 'Diaz']; // seed: every third learner is at the south site

async function open(page: Page, tenant: string, role: string, route = 'page.learners', args = '') {
  const tok = seeded()[tenant].tokens[role];
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await signIn(page, tok);
  await page.goto(`/?tenant=${tenant}&roles=${role}&client=web-1&locale=en#/${route}${args ? `?${args}` : ''}`);
  await page.locator('.app[data-state="ready"]').waitFor();
  return errors;
}
const total = (page: Page) => page.locator('.records [data-total]').first();
const bar = (page: Page) => page.locator('[data-node="filters"]');
/** Filter bar: `field` is one of `values` (checkboxes of the closed list), then Apply. */
async function filterIn(page: Page, field: string, values: string[], op = 'in') {
  const term = bar(page).locator(`[data-group] > [data-field="${field}"]`).first();
  await term.locator('select').first().selectOption(op);
  for (const v of values) await term.locator(`input[type="checkbox"][value="${v}"]`).check();
  await bar(page).getByRole('button', { name: 'Apply' }).click();
}
const rows = (page: Page) => page.locator('.records tbody tr');

test.describe('agency A: table, KPI cards and drawers', () => {
  test('coordinator: own site only, and the API refuses another site', async ({ page, request }) => {
    const s = seeded()['oakridge-tutoring'];
    await open(page, 'oakridge-tutoring', 'coordinator');
    await expect(total(page)).toHaveAttribute('data-total', '9');
    for (const name of SOUTH) await expect(page.locator('.records')).not.toContainText(name);
    const south = s.ids.l0; // a south learner
    const auth = { authorization: `Bearer ${s.tokens.coordinator}` };
    expect((await request.get(`/v1/records/learner/${south}`, { headers: auth })).status()).toBe(404);
    expect((await request.post(`/v1/records/learner/${south}/archive`, { headers: auth })).status()).toBe(404);
    const csv = await (await request.get('/v1/records/learner/export.csv?fields=last_name', { headers: auth })).text();
    for (const name of SOUTH) expect(csv).not.toContain(name);
    // the same id through the UI: the drawer stays empty
    await page.goto(page.url().replace(/#.*/, `#/page.learners?id=${south}`));
    await expect(page.locator('[data-node="detail"]')).toHaveCount(0);
  });

  test('list: KPIs, search, filters, sort, paging, export', async ({ page }) => {
    const errors = await open(page, 'oakridge-tutoring', 'manager');
    await expect(total(page)).toHaveAttribute('data-total', '14');
    await expect(page.locator('[data-node="kpi_active"]')).toHaveAttribute('data-value', '14');
    await expect(page.locator('[data-node="kpi_remote"]')).toHaveAttribute('data-value', '4');
    await expect(rows(page)).toHaveCount(10);
    await expect(rows(page).first()).toContainText('Ali');
    await page.getByRole('button', { name: 'Next' }).click();
    await expect(rows(page)).toHaveCount(4);
    await page.getByRole('searchbox').fill('wei');
    await expect(total(page)).toHaveAttribute('data-total', '1');
    await page.getByRole('searchbox').fill('');
    await filterIn(page, 'level', ['high']);
    await expect(total(page)).toHaveAttribute('data-total', '3');
    await page.getByRole('button', { name: 'Last name' }).click(); // asc
    await page.getByRole('button', { name: 'Last name' }).click(); // desc
    await expect(page.getByRole('columnheader', { name: 'Last name' })).toHaveAttribute('aria-sort', 'descending');
    await expect(rows(page).first()).toContainText('Wei');
    await page.getByRole('button', { name: 'Export CSV' }).click();
    await expect.poll(() => page.evaluate(() => (globalThis as any).__lastExport)).toContain('"Last name","First name","Level"');
    const csv: string = await page.evaluate(() => (globalThis as any).__lastExport);
    expect(csv.trim().split('\r\n')).toHaveLength(4); // header + the 3 filtered rows, not the page
    expect(csv).toContain('High school');
    expect(errors).toEqual([]);
  });

  test('filter bar: typed terms, OR groups, refs that are not visible reveal nothing; saved views', async ({ page, request }) => {
    const s = seeded()['oakridge-tutoring'];
    const errors = await open(page, 'oakridge-tutoring', 'manager');
    await expect(total(page)).toHaveAttribute('data-total', '14');
    await filterIn(page, 'level', ['high', 'middle']);
    await expect(bar(page)).toHaveAttribute('data-filter', /"op":"in"/);
    await expect(total(page)).not.toHaveAttribute('data-total', '14');
    const both = Number(await total(page).getAttribute('data-total'));
    expect(both).toBeGreaterThan(3);
    await expect(bar(page)).toHaveAttribute('data-filter', /"op":"in"/);
    // not_in on the same field is the complement among the 14
    await bar(page).getByRole('button', { name: 'Clear' }).click();
    await expect(total(page)).toHaveAttribute('data-total', '14');
    await filterIn(page, 'level', ['high', 'middle'], 'not_in');
    await expect(total(page)).toHaveAttribute('data-total', String(14 - both));
    // an OR group: level is high, or the last name contains "wei"
    await bar(page).getByRole('button', { name: 'Clear' }).click();
    const lvl = bar(page).locator('[data-group]').filter({ has: page.locator('[data-field="level"]') }).first();
    await lvl.locator('select').first().selectOption('in');
    await lvl.locator('input[value="high"]').check();
    await lvl.getByRole('button', { name: '+ or' }).click();
    const alt = lvl.locator('[data-field]').nth(1);
    await alt.locator('select').first().selectOption('last_name');
    await lvl.locator('[data-field="last_name"] select').nth(1).selectOption('contains');
    await lvl.locator('[data-field="last_name"] input[type="search"]').fill('wei');
    await bar(page).getByRole('button', { name: 'Apply' }).click();
    await expect(bar(page)).toHaveAttribute('data-filter', /"or":/);
    await expect(total(page)).not.toHaveAttribute('data-total', '14');
    const highOrWei = Number(await total(page).getAttribute('data-total'));
    expect(highOrWei).toBeGreaterThanOrEqual(3);
    // saved view: save, leave, apply again (filter and bar come back), delete
    await page.getByLabel('View name').fill('High or Wei');
    await page.getByRole('button', { name: 'Save view' }).click();
    const views = page.locator('[data-node="views"]');
    await expect(views).toHaveAttribute('data-view', /.+/);
    await views.locator('select').selectOption({ label: 'No view' });
    await expect(total(page)).toHaveAttribute('data-total', '14');
    await views.locator('select').selectOption({ label: 'High or Wei' });
    await expect(total(page)).toHaveAttribute('data-total', String(highOrWei));
    await expect(bar(page).locator('input[value="high"]')).toBeChecked();
    await views.getByRole('button', { name: 'Delete view' }).click();
    await expect(views.locator('option', { hasText: 'High or Wei' })).toHaveCount(0);
    await bar(page).getByRole('button', { name: 'Clear' }).click();
    await expect(total(page)).toHaveAttribute('data-total', '14');
    // A coordinator filtering on another site's cohort gets exactly what a random id gets (no existence leak).
    const auth = { authorization: `Bearer ${s.tokens.coordinator}` };
    const by = async (id: string) => {
      const f = encodeURIComponent(JSON.stringify({ field: 'group_id', op: 'eq', value: id }));
      const r = await request.get(`/v1/records/learner?filter=${f}`, { headers: auth });
      return [r.status(), (await r.json()).total];
    };
    expect(await by(s.ids.g_south)).toEqual(await by('00000000-0000-7000-8000-000000000000'));
    expect(errors).toEqual([]);
  });

  test('drawer detail, edit with live validation from the server preview, create', async ({ page, request }) => {
    const s = seeded()['oakridge-tutoring'];
    await open(page, 'oakridge-tutoring', 'manager');
    // Every check is the server's: the form previews the write (`?dry_run=true`) and evaluates no rule itself.
    const previews: string[] = [];
    page.on('request', (r) => r.url().includes('dry_run=true') && previews.push(`${r.method()} ${new URL(r.url()).pathname}`));
    await page.getByRole('link', { name: 'Ortiz' }).click();
    const drawer = page.getByRole('dialog', { name: 'Learner' });
    await expect(drawer).toContainText('Middle school');
    await drawer.getByRole('link', { name: 'Edit' }).click();
    const form = page.getByRole('dialog', { name: 'Edit learner' });
    const edit = form.locator('form');
    await expect(form.getByLabel('First name *')).toHaveValue('Ben');
    // Typing shows the refusal the write would get, at its field, with the pack's text, before any save.
    await form.getByLabel('First name *').fill('B');
    await expect(form.getByRole('alert')).toContainText('at least 2');
    await expect(form.getByLabel('First name *')).toHaveAttribute('aria-invalid', 'true');
    await form.getByLabel('First name *').fill('Benedict');
    await expect(edit).toHaveAttribute('data-preview', 'ok');
    await expect(form.getByRole('alert')).toHaveCount(0);
    await form.getByLabel('Email').fill('not-an-email');
    await expect(form.getByRole('alert')).toContainText('valid email');
    expect(previews.length).toBeGreaterThan(0);
    expect(previews.every((p) => p.startsWith('PATCH /v1/records/learner/'))).toBe(true);
    // A preview writes nothing: the stored record is unchanged while the form shows the edits.
    const ortiz = (await (await request.get(`/v1/records/learner?q=Ortiz`, { headers: { authorization: `Bearer ${s.tokens.manager}` } })).json()).items[0];
    expect(ortiz.first_name).toBe('Ben');
    // Saving anyway: the real write gives the same refusal.
    await form.getByRole('button', { name: 'Save' }).click();
    await expect(form.getByRole('alert')).toContainText('valid email');
    await form.getByLabel('Email').fill('ben@example.org');
    await form.getByRole('textbox', { name: 'Notes' }).fill('Prefers evenings');
    await expect(edit).toHaveAttribute('data-preview', 'ok');
    await form.getByRole('button', { name: 'Save' }).click();
    await expect(page.getByRole('dialog', { name: 'Learner' })).toContainText('Prefers evenings');
    // create
    await expect(page).not.toHaveURL(/edit=/); // the save's route change has landed
    await page.getByRole('dialog', { name: 'Learner' }).getByRole('link', { name: 'Close' }).click(); // the drawer is modal
    await page.getByRole('toolbar', { name: 'Learners' }).getByRole('link', { name: 'New learner' }).click();
    const nf = page.getByRole('dialog', { name: 'New learner' });
    // Live on a create: the touched field's refusal shows; fields not reached yet stay quiet until a save.
    await nf.getByLabel('First name *').fill('Z');
    await expect(nf.getByRole('alert')).toHaveCount(1);
    await expect(nf.getByRole('alert')).toContainText('at least 2');
    await nf.getByLabel('First name *').fill('Zoe');
    await expect(nf.locator('form')).toHaveAttribute('data-preview', 'refused'); // still incomplete: last name missing
    await expect(nf.getByRole('alert')).toHaveCount(0);
    await nf.getByRole('button', { name: 'Save' }).click();
    await expect(nf.getByRole('alert').first()).toBeVisible(); // required fields
    await nf.getByLabel('Last name *').fill('Young');
    // The site is chosen with the ref-picker: a search over the org units the caller reaches, shown by name.
    await nf.getByLabel('Site *').fill('north');
    await nf.getByRole('option', { name: 'North site' }).click();
    await expect(nf.getByLabel('Site *')).toHaveValue('North site');
    await nf.getByLabel('Level *').selectOption('adult');
    await expect(nf.locator('form')).toHaveAttribute('data-preview', 'ok');
    await expect(nf.getByRole('alert')).toHaveCount(0);
    await expect(total(page)).toHaveAttribute('data-total', '14'); // previews created nothing
    expect(previews.some((p) => p === 'POST /v1/records/learner')).toBe(true);
    await nf.getByRole('button', { name: 'Save' }).click();
    await expect(page.getByRole('dialog', { name: 'Learner' })).toContainText('Young');
    await expect(total(page)).toHaveAttribute('data-total', '15');
  });

  test('row actions follow per-row flags: assign to a group, archive, reactivate', async ({ page }) => {
    await open(page, 'oakridge-tutoring', 'manager');
    // a confirmed action asks in the app's own dialog (G-UX-2): say yes each time it opens
    await page.addLocatorHandler(page.getByRole('alertdialog'), (d) => d.locator('[data-confirm="yes"]').click());
    const row = rows(page).filter({ hasText: 'Kim' });
    await row.getByRole('button', { name: 'Assign to a group' }).click();
    await row.getByLabel('Group').selectOption({ label: 'North evening' });
    await row.getByRole('button', { name: 'Save' }).click();
    await expect(page.locator('.toast')).toBeVisible();
    await row.getByRole('button', { name: 'Archive' }).click();
    await expect(row).toContainText('Archived');
    await expect(row.getByRole('button', { name: 'Archive' })).toHaveAttribute('aria-disabled', 'true');
    await expect(row.getByRole('button', { name: 'Assign to a group' })).toHaveAttribute('aria-disabled', 'true');
    await expect(page.locator('[data-node="kpi_archived"]')).toHaveAttribute('data-value', '1');
    // Archived is read-only: only the declared command leaves it (round trip back to active).
    await row.getByRole('button', { name: 'Reactivate' }).click();
    await expect(row).not.toContainText('Archived');
    await expect(row.getByRole('button', { name: 'Archive' })).not.toHaveAttribute('aria-disabled', 'true');
    await expect(row.getByRole('button', { name: 'Reactivate' })).toHaveAttribute('aria-disabled', 'true');
    await expect(page.locator('[data-node="kpi_archived"]')).toHaveAttribute('data-value', '0');
  });

});

test.describe('agency B: cards, side detail, separate form page (same blocks, no code)', () => {
  test('cards by default, view toggle, mode filter, side detail and edit page', async ({ page }) => {
    const errors = await open(page, 'lumen-learning', 'manager');
    await expect(page.locator('.records .card')).toHaveCount(6);
    await expect(page.locator('.records table')).toHaveCount(0);
    await expect(page.locator('[data-node="kpi_archived"]')).toHaveCount(0);
    await page.getByLabel('Mode').selectOption('remote');
    await expect(total(page)).toHaveAttribute('data-total', '4');
    await page.getByRole('button', { name: 'table' }).click();
    await expect(page.locator('.records table')).toHaveCount(1);
    await page.getByRole('link', { name: 'Ortiz' }).click();
    const detail = page.locator('[data-node="detail"]');
    await expect(detail).toContainText('Remote');
    await expect(page.getByRole('dialog')).toHaveCount(0); // no drawer in this agency
    await detail.getByRole('link', { name: 'Change details' }).click();
    await expect(page.getByRole('form', { name: 'Change details' })).toBeVisible();
    await expect(page.getByLabel('Last name *')).toHaveValue('Ortiz');
    expect(errors).toEqual([]);
  });

  test('coordinator sees only own site here too', async ({ page }) => {
    await open(page, 'lumen-learning', 'coordinator');
    await expect(total(page)).toHaveAttribute('data-total', '9');
  });
});
