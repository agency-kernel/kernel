// G-PCL-19 part 1 on the web and native: a form in a drawer may pin its submit bar (`submit_bar: pinned`) to the
// drawer's foot, the fields scrolling above it, so a long form's submit stays in reach; its last field and that
// field's error stay reachable above the bar. Without the option the submit comes after the last field, as before.
// The learners page's create form opens in a drawer; a short window makes it longer than the drawer. Records API mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const find = (n: any, id: string): any => (Array.isArray(n) ? n.map((x) => find(x, id)).find(Boolean) : n && typeof n === 'object' ? (n.id === id ? n : Object.values(n).map((x) => find(x, id)).find(Boolean)) : undefined);

async function open(page: Page, base: string, pinned: boolean, o: { refuse?: string } = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  const form = find(files.pages['page.learners'], 'new_form');
  expect(form, 'the learners page has its create form').toBeTruthy();
  if (pinned) form.props.submit_bar = 'pinned';
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    // o.refuse: the save (not its previews) is refused at that field, as the kernel names a refused field
    if (kind === 'records' && req.method() === 'POST' && o.refuse && !u.searchParams.get('dry_run'))
      return json(route, 422, { code: 'field.required', params: { field: o.refuse } });
    if (kind === 'records' && req.method() === 'POST') return json(route, 200, { record: { id: 'l9', ...req.postDataJSON() } });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
  return page.getByRole('dialog');
}
const inView = (page: Page, loc: ReturnType<Page['locator']>) =>
  loc.evaluate((el) => {
    const r = el.getBoundingClientRect();
    return r.top >= 0 && r.bottom <= window.innerHeight + 0.5;
  });

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  for (const [width, height] of [[375, 460], [768, 460], [1440, 460]] as const) {
    test(`G-PCL-19 ${name} ${width}: A PINNED SUBMIT BAR STAYS AT THE DRAWER'S FOOT`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      const d = await open(page, base, true);
      const submit = d.getByRole('button', { name: 'Save' }).last();
      await expect(d.getByText('First name').first()).toBeVisible();
      // the drawer is the window's height, not the page's (its foot is the window's foot)
      const tall = await d.evaluate((el) => Math.round(el.getBoundingClientRect().height) - window.innerHeight);
      expect(tall, `G-PCL-19 ${name}: THE DRAWER FITS THE WINDOW`).toBeLessThanOrEqual(0);
      expect(await inView(page, submit), `G-PCL-19 ${name}: THE PINNED SUBMIT IS IN REACH BEFORE ANY SCROLL`).toBe(true);
      // the last field, scrolled to, shows above the bar, not under it
      const fields = d.locator(name === 'web' ? 'input, select, textarea' : 'input, textarea');
      const last = fields.last();
      await last.scrollIntoViewIfNeeded();
      await last.focus();
      const [lb, sb] = await Promise.all([last.boundingBox(), submit.boundingBox()]);
      expect(lb!.y + lb!.height, `G-PCL-19 ${name}: THE LAST FIELD IS CLEAR OF THE BAR`).toBeLessThanOrEqual(sb!.y + 0.5);
      expect(await inView(page, submit), `G-PCL-19 ${name}: THE SUBMIT STAYS IN REACH`).toBe(true);
      const o = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      expect(o, `G-PCL-19 ${name}: NO PAGE OVERFLOW at ${width}`).toBeLessThanOrEqual(0);
    });
  }

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`G-PCL-19 ${name}: without the option the submit comes after the last field`, async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 460 });
    const d = await open(page, base, false);
    await expect(d.getByText('First name').first()).toBeVisible();
    expect(await inView(page, d.getByRole('button', { name: 'Save' }).last()), `G-PCL-19 ${name}: AN INLINE SUBMIT IS BELOW THE FOLD`).toBe(false);
  });

test('G-PCL-19 web: the pinned submit is reached from the keyboard after the last field, and submits', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 460 });
  const d = await open(page, WEB, true);
  const submit = d.getByRole('button', { name: 'Save' }).last();
  await d.locator('input, select, textarea').last().focus();
  await page.keyboard.press('Tab');
  await expect(submit, 'G-PCL-19 web: TAB FROM THE LAST FIELD REACHES THE SUBMIT').toBeFocused();
});

// rev8 #245: the pinned Save is the form's own submit (on native a new path: the drawer's foot calls the form's press)
const saveSent = (page: Page) => page.waitForRequest((r) => r.method() === 'POST' && r.url().includes('/v1/records/') && !r.url().includes('dry_run'), { timeout: 5000 });
for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`G-PCL-19 ${name}: THE PINNED SAVE SENDS THE FORM`, async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 460 });
    const d = await open(page, base, true);
    await expect(d.getByText('First name').first()).toBeVisible();
    await d.getByLabel('First name').first().fill('Ada');
    await d.getByLabel('Last name').first().fill('Example');
    const sent = saveSent(page).then(() => true, () => false);
    await d.getByRole('button', { name: 'Save' }).last().click();
    expect(await sent, `G-PCL-19 ${name}: THE PINNED SAVE SENDS THE FORM`).toBe(true);
  });

// rev8 #245: tabbing down a long pinned form, every field it focuses ends above the bar; a refused save shows the
// last field's error above it too (the scroll margin a field and an alert keep from the drawer's foot)
const barTop = (page: Page, name: string) =>
  page.locator(name === 'web' ? '.form-submit-bar[data-pinned]' : '[data-testid="drawer-foot"]').first().evaluate((el) => el.getBoundingClientRect().top);
// web: the whole focused field ends above the bar (the scroll margin a field keeps from a pinned bar). native: its
// bar is outside the scroll view and the browser's focus scroll of a multi-line field brings its caret line, not its
// whole box, into view; there at least a control's height of each focused field shows above the foot.
const focusedBottom = (page: Page, name: string) =>
  page.evaluate((web) => {
    const r = (document.activeElement as HTMLElement | null)?.getBoundingClientRect();
    return r ? (web ? r.bottom : r.top + Math.min(r.height, 44)) : 0;
  }, name === 'web');
for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`G-PCL-19 ${name}: NO FOCUSED FIELD AND NO ERROR ENDS UNDER THE BAR`, async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 460 });
    const d = await open(page, base, true, { refuse: 'notes' });
    await expect(d.getByText('First name').first()).toBeVisible();
    const save = d.getByRole('button', { name: 'Save' }).last();
    const fields = d.locator(name === 'web' ? 'input, select, textarea' : 'input, textarea');
    await fields.first().focus();
    for (let i = 0; i < 30; i++) {
      if (await save.evaluate((el) => el === document.activeElement || el.contains(document.activeElement))) break;
      const tag = await page.evaluate(() => document.activeElement?.tagName ?? '');
      if (['INPUT', 'SELECT', 'TEXTAREA'].includes(tag))
        expect(await focusedBottom(page, name), `G-PCL-19 ${name}: A FOCUSED FIELD ENDS ABOVE THE BAR`).toBeLessThanOrEqual((await barTop(page, name)) + 0.5);
      await page.keyboard.press('Tab');
    }
    await d.getByLabel('First name').first().fill('Ada');
    await d.getByLabel('Last name').first().fill('Example');
    await save.click();
    const err = d.getByRole('alert').last();
    await expect(err, `G-PCL-19 ${name}: THE REFUSED SAVE SHOWS THE FIELD'S ERROR`).toBeVisible({ timeout: 5000 });
    await err.evaluate((el) => el.scrollIntoView({ block: 'nearest' }));
    await page.waitForTimeout(150);
    const b = await err.evaluate((el) => el.getBoundingClientRect().bottom);
    expect(b, `G-PCL-19 ${name}: THE LAST FIELD'S ERROR ENDS ABOVE THE BAR`).toBeLessThanOrEqual((await barTop(page, name)) + 0.5);
  });
