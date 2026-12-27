// G-PCC-PICKER-CLEAR (k-ui-picker-clear): the single reference picker of an optional field has a clear button once it is
// set; clearing empties it and sends null. A required field shows none. Web and native, on oakridge's learner create
// form (its site picker), the records API mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const STORED = { id: 'p1', first_name: 'Ada', last_name: 'Example', site_id: 's7', site_label: 'North campus', version: 2, _can: { edit: true } };
const SITES = [{ id: 's7', name: 'North campus', display_name: 'North campus', can: {} }];

async function setUp(page: Page, base: string, o: { required?: boolean; edit?: boolean; dependsOnEmail?: boolean; hold?: Promise<void> } = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  // o.edit: the learner edit form gets the create form's site picker (the pack's edit form leaves the site out)
  if (o.edit) {
    const forms: any[] = [];
    const visit = (n: any) => { if (n?.block === 'form@2') forms.push(n); for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit); };
    visit(files.pages['page.learners'].layout);
    const pickerOf = (f: any) => f.props.layout.flatMap((g: any) => g.fields).find((x: any) => x?.field === 'site_id');
    const picker = pickerOf(forms.find((f) => f.props.mode === 'create'));
    forms.find((f) => f.props.mode === 'edit').props.layout.find((g: any) => g.fields.includes('level')).fields.unshift(structuredClone(picker));
  }
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const posts: { dry: boolean; body: any }[] = [];
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    // o.edit: the stored learner as the server answers it, its site's name in the field's label column (rev8 #249)
    if (o.edit && kind === 'records' && entity === 'learner' && id === 'p1') {
      if (req.method() === 'GET') return (o.hold ?? Promise.resolve()).then(() => json(route, 200, { record: STORED, ...STORED }));
      const body = req.postDataJSON();
      const dry = u.searchParams.get('dry_run') === 'true';
      posts.push({ dry, body });
      return json(route, 200, { record: { ...STORED, ...body } });
    }
    if (kind === 'records' && entity === 'learner' && !id && req.method() === 'POST') {
      const body = req.postDataJSON();
      const dry = u.searchParams.get('dry_run') === 'true';
      posts.push({ dry, body });
      return json(route, dry ? 200 : 201, dry ? { record: { id: 'p9', ...body } } : { id: 'p9', ...body });
    }
    if (kind === 'meta' && entity === 'learner') {
      const m: any = meta(entity);
      if (o.required) m.fields = m.fields.map((f: any) => (f.name === 'site_id' ? { ...f, required: true } : f));
      if (o.edit) m.fields = m.fields.map((f: any) => (f.name === 'site_id' ? { ...f, label_column: 'site_label' } : f));
      // rev7 #332: the site depends on the email, so typing one clears the site
      if (o.dependsOnEmail)
        m.fields = m.fields.map((f: any) => (f.name === 'site_id' ? { ...f, source: { where: {}, live: [], code: null, search: null, auto_select: false, fill: [], locked: [], ...f.source, depends: [{ on: 'email', match: 'email', or_empty: true, when_empty: 'all' }] } } : f));
      return json(route, 200, m);
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    // o.dependsOnEmail: no site matches a learner's email, so a list narrowed by one holds none
    if (kind === 'records' && entity === 'org_unit' && !id)
      return json(route, 200, o.dependsOnEmail && u.search.includes('email') ? { items: [], total: 0, can: {} } : { items: SITES, total: 1, can: {} });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    // o.hold: the list holds the learner (no label column), so the form opens on it before its full record arrives
    if (o.hold && kind === 'records' && entity === 'learner' && !id) {
      const { site_label: _, ...row } = STORED;
      return json(route, 200, { items: [row], total: 1, can: { create: true } });
    }
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?${o.edit ? 'edit=p1' : 'new=1'}`);
  return { posts };
}

const site = (page: Page) => page.getByRole('combobox', { name: /Site/ }).first();
const clear = (page: Page) => page.getByRole('button', { name: /^Clear: Site/ });

async function pick(page: Page) {
  await site(page).click();
  await page.getByRole('option', { name: 'North campus' }).click();
  await expect(site(page)).toHaveValue('North campus');
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  for (const width of [375, 1440])
    test(`PICKER CLEAR ${name} ${width}: AN OPTIONAL REFERENCE CAN BE CLEARED, AND NULL IS SENT`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      const { posts } = await setUp(page, base);
      await expect(site(page)).toBeVisible();
      await expect(clear(page), 'no clear button while the field is empty').toHaveCount(0);
      await pick(page);
      await expect(clear(page), `PICKER CLEAR ${name}: A SET OPTIONAL REFERENCE HAS A CLEAR BUTTON`).toBeVisible();
      const box = (await clear(page).boundingBox())!;
      expect(box.width, 'a full target').toBeGreaterThanOrEqual(24);
      // the keyboard reaches it and presses it
      await clear(page).focus();
      await page.keyboard.press('Enter');
      await expect(site(page), `PICKER CLEAR ${name}: CLEARING EMPTIES THE FIELD`).toHaveValue('');
      await expect(clear(page)).toHaveCount(0);
      await page.getByLabel('First name').first().fill('Ada');
      await expect.poll(() => posts.filter((x) => x.dry).at(-1)?.body, { message: `PICKER CLEAR ${name}: NULL IS SENT` }).toMatchObject({ site_id: null });
      const o = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      expect(o, `no page overflow at ${width}`).toBeLessThanOrEqual(0);
    });

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`PICKER CLEAR ${name}: A REQUIRED REFERENCE HAS NO CLEAR BUTTON`, async ({ page }) => {
    await setUp(page, base, { required: true });
    await pick(page);
    await page.waitForTimeout(200);
    await expect(clear(page), `PICKER CLEAR ${name}: NO CLEAR ON A REQUIRED FIELD`).toHaveCount(0);
  });

// rev8 #249: on an edit form the stored record names its site in the label column; a cleared field must not show it
for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`G-PCC-PICKER-CLEAR ${name}: AN EDIT FORM'S CLEARED FIELD SHOWS NO STORED NAME`, async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 800 });
    const { posts } = await setUp(page, base, { edit: true });
    await expect(site(page)).toHaveValue('North campus');
    await clear(page).click();
    await page.locator('body').click({ position: { x: 2, y: 2 } }).catch(() => {});
    await page.waitForTimeout(300);
    await expect(site(page), `G-PCC-PICKER-CLEAR ${name}: AN EDIT FORM'S CLEARED FIELD SHOWS NO STORED NAME`).toHaveValue('');
    await expect.poll(() => posts.some((p) => p.body.site_id === null), { timeout: 5000 }).toBe(true);
  });

// rev7 #332: the web form names a picked reference through pickedName too. A field cleared because another field
// changed (here the email, on which the site depends) shows no stored name over its empty value.
for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`G-PCC-PICKER-CLEAR ${name}: A FIELD CLEARED BY ANOTHER SHOWS NO STORED NAME`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    let release!: () => void;
    const hold = new Promise<void>((r) => (release = r));
    const { posts } = await setUp(page, base, { edit: true, dependsOnEmail: true, hold });
    await page.getByLabel('Email', { exact: true }).fill('ada@example.test');
    await page.waitForTimeout(500);
    release();
    await expect.poll(() => posts.filter((p) => p.dry).at(-1)?.body, { message: 'the site is cleared by the email' }).toMatchObject({ site_id: null });
    await expect(site(page), `G-PCC-PICKER-CLEAR ${name}: A FIELD CLEARED BY ANOTHER SHOWS NO STORED NAME`).toHaveValue('');
  });
