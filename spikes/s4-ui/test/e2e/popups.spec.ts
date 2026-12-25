// ADR 036 on screen, web and native: a popup at sign-in with the keyboard kept inside, a blocking one that only its
// own button ends, a banner, and none over unsaved input. `/v1/popups` is mocked as the server answers it.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const page_ = (id: string) => ({
  format: 'ui/1', id: `page.${id}`, route: `/${id}`, title: { t: 'title.learners' },
  layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'person', block: 'form@2', props: {
    entity: 'individual', mode: 'create', title: { t: 'title.learners' }, command: 'learner.create', layout: [{ fields: ['first_name', 'last_name'] }] } }] },
});
const popup = (over: object) => ({ id: 'p', revision: 3, as: 'dialog', blocking: false, title: 'Sessions', text: '{open} to complete', params: { open: 2 }, actions: [], snooze: false, ...over });

/** `only`: the form also asks for a kind, of which there is one, so the form chooses it by itself (ADR 035). */
async function open(page: Page, base: string, answer: (at: string, seen: string[]) => object | Promise<object>, only = false) {
  const files: any = structuredClone(loadTenant(TENANT));
  for (const id of ['one', 'two']) files.pages[`page.${id}`] = page_(id);
  if (only) {
    files.tenant.queries['q.kinds'] = { entity: 'ref_item', kind: 'list', fields: ['id', 'label'], args: { sort: 'label' } };
    files.cedar.roles.manager.queries.push('q.kinds');
    files.pages['page.one'].layout.children[0].props.layout[0].fields.push({ field: 'kind_id', picker: { query: 'q.kinds' } });
  }
  files.navigation.popups = true;
  files.navigation.sign_out = {};
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries }));
  const calls: string[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, a, b] = u.pathname.split('/').filter(Boolean);
    if (kind === 'popups' && a === 'now') {
      const at = u.searchParams.get('at')!;
      calls.push(`ask ${at}`);
      return json(route, 200, { popup: null, banners: [], ...(await answer(at, (u.searchParams.get('seen') ?? '').split(','))) });
    }
    if (kind === 'popups') {
      calls.push(`${b} ${a}@${route.request().postDataJSON().revision}`);
      return json(route, 200, {});
    }
    if (only && kind === 'meta' && a === 'individual') {
      const m: any = meta(a);
      const source = { where: {}, live: ['active'], depends: [], code: null, search: null, auto_select: true, fill: [], locked: [] };
      m.fields.push({ name: 'kind_id', type: 'uuid', nullable: true, required: false, label: 'Kind', rules: {}, ref: 'ref_item', label_column: null, options: [], source });
      return json(route, 200, m);
    }
    if (only && kind === 'records' && a === 'ref_item') return json(route, 200, { items: [{ id: 'k1', label: 'Only kind', status: 'active' }], total: 1, can: {} });
    if (kind === 'meta') return blueprints[a] ? json(route, 200, meta(a)) : json(route, 404, {});
    if (u.searchParams.get('dry_run') === 'true') return json(route, 200, { record: { id: 'new', ...route.request().postDataJSON() } });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.one`);
  return calls;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`popups ${name}: shown at sign-in, closed once, its button opens the page`, async ({ page }) => {
    const p = popup({ actions: [{ route: 'page.two', label: 'Open them' }], snooze: true });
    const calls = await open(page, base, (at, seen) => (at === 'sign_in' && !seen.includes('p') ? { popup: p } : {}));
    const box = page.getByRole('dialog', { name: 'Sessions' });
    await expect(box).toContainText('2 to complete');
    await expect(box.getByRole('button')).toHaveText(['Open them', 'Remind me later', 'Close']);
    await box.getByRole('button', { name: 'Open them' }).click();
    await expect(box).toHaveCount(0);
    await expect(page).toHaveURL(/page\.two/);
    await expect.poll(() => calls.length).toBeGreaterThan(3);
    expect(calls.filter((c) => c === 'ask sign_in'), `POPUP UI ${name}: a page opened counts as a new sign-in`).toHaveLength(1);
    await expect.poll(() => calls).toContain('ask page:page.two');
    expect(calls.slice(0, 3)).toEqual(['ask sign_in', 'shown p@3', 'close p@3']);
  });

  for (const as of ['dialog', 'screen']) {
    test(`popups ${name}: a blocking ${as} ends by its own button only`, async ({ page }) => {
      let agreed = false;
      const p = popup({ blocking: true, as, actions: [{ acknowledge: true, label: 'I agree' }] });
      const calls = await open(page, base, () => (agreed ? {} : { popup: p }));
      const box = page.getByRole('dialog', { name: 'Sessions' });
      await expect(box).toBeVisible();
      await page.keyboard.press('Escape');
      await expect(box, `POPUP UI ${name}: Escape closed a blocking popup`).toBeVisible();
      await expect(box.getByRole('button')).toHaveText(['Sign out', 'I agree']);
      // over the whole app, its navigation too: the popup takes the click
      const link = (await page.getByRole('navigation').getByText('Settings').boundingBox())!;
      const hit = await page.evaluate(([x, y]) => !!document.elementFromPoint(x, y)?.closest('nav, [role="navigation"]'), [link.x + link.width / 2, link.y + link.height / 2]);
      expect(hit, `POPUP UI ${name}: the navigation stays reachable under a blocking popup`).toBe(false);
      // a press beside the dialog (on the scrim), or on the text of a full screen, leaves the keyboard inside
      const inside = () => box.evaluate((el) => el.contains(document.activeElement));
      await expect.poll(inside).toBe(true); // native: once its opening has ended
      await page.mouse.click(3, 3);
      for (let i = 0; i < 3; i++) await page.keyboard.press('Shift+Tab');
      expect(await inside(), `POPUP UI ${name}: a click beside a blocking popup lets the keyboard out`).toBe(true);
      agreed = true;
      await box.getByRole('button', { name: 'I agree' }).click();
      await expect(box).toHaveCount(0);
      expect(calls).toContain('done p@3');
      expect(calls).not.toContain('close p@3');
    });
  }

  test(`popups ${name}: a banner above the page goes when closed; a page has its own popup`, async ({ page }) => {
    const calls = await open(page, base, (at) => (at === 'page:page.two' ? { popup: popup({}) } : { banners: [popup({ id: 'b', as: 'banner', title: 'Closed on Friday', text: null })] }));
    await expect(page.getByText('Closed on Friday')).toHaveCount(1);
    await page.getByRole('button', { name: 'Close', exact: true }).click();
    await expect(page.getByText('Closed on Friday')).toHaveCount(0);
    expect(calls).toContain('close b@3');
    await page.evaluate(() => (location.hash = '#/page.two'));
    await expect(page.getByRole('dialog', { name: 'Sessions' })).toBeVisible();
  });

  test(`popups ${name}: input the server would accept is still unsaved`, async ({ page }) => {
    let give = () => {};
    const typed = new Promise<void>((r) => (give = r));
    await open(page, base, async (at, seen) => (at === 'sign_in' && !seen.includes('p') ? (await typed, { popup: popup({}) }) : {}));
    const previewed = page.waitForResponse((r) => r.url().includes('dry_run=true'));
    await page.getByRole('textbox', { name: /^first name/i }).fill('Ada');
    await previewed;
    await expect(page.getByText('internal.error')).toHaveCount(0);
    await page.waitForTimeout(100); // the preview's answer is drawn
    const asked = page.waitForResponse((r) => r.url().includes('/popups/now'));
    give();
    await asked;
    await page.waitForTimeout(300);
    await expect(page.getByRole('dialog'), `POPUP UI ${name}: a popup opened over input that is not saved`).toHaveCount(0);
    await page.getByRole('button', { name: /save|create|add/i }).last().click();
    await expect(page.getByRole('dialog', { name: 'Sessions' })).toBeVisible();
  });

  test(`popups ${name}: what a form chose by itself is not input`, async ({ page }) => {
    let give = () => {};
    const chosen = new Promise<void>((r) => (give = r));
    await open(page, base, async (at, seen) => (at === 'sign_in' && !seen.includes('p') ? (await chosen, { popup: popup({}) }) : {}), true);
    await expect(page.getByLabel('Kind', { exact: true }).and(page.locator('input'))).toHaveValue('Only kind');
    give();
    await expect(page.getByRole('dialog', { name: 'Sessions' }), `POPUP UI ${name}: a form nobody typed in holds the popup`).toBeVisible();
  });
}

test('popups web: focus goes in, Tab stays inside, Escape closes', async ({ page }) => {
  let on = false;
  await open(page, WEB, (at, seen) => (on && at === 'page:page.two' && !seen.includes('p') ? { popup: popup({ actions: [{ route: 'page.one', label: 'Go' }] }) } : {}));
  await expect(page.getByRole('textbox', { name: /^first name/i })).toBeVisible();
  on = true;
  await page.evaluate(() => (location.hash = '#/page.two'));
  const box = page.getByRole('dialog', { name: 'Sessions' });
  await expect(box).toBeFocused();
  for (let i = 0; i < 4; i++) await page.keyboard.press('Tab');
  expect(await box.evaluate((el) => el.contains(document.activeElement)), 'POPUP UI: Tab left the popup').toBe(true);
  await page.keyboard.press('Escape');
  await expect(box).toHaveCount(0);
});

test('popups web: one waits until the form is saved or left, and gives the focus back', async ({ page }) => {
  let on = false;
  const calls = await open(page, WEB, (at) => (on && at.startsWith('after:') ? { popup: popup({}) } : {}));
  await page.getByRole('textbox', { name: /^first name/i }).fill('Ada');
  on = true;
  await page.evaluate(() => (location.hash = '#/page.one?x=1'));
  await expect(page.getByRole('dialog')).toHaveCount(0);
  const save = page.getByRole('button', { name: /save|create|add/i }).last();
  await save.click();
  await expect(page.getByRole('dialog', { name: 'Sessions' })).toBeVisible();
  on = false;
  await page.keyboard.press('Escape');
  await expect(save, 'POPUP UI: the focus is not given back').toBeFocused();
  expect(calls).toContain('ask after:learner.create');
});
