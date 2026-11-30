// The segmented widget (block B8) in the browser: a form field with `widget: segmented` and a short closed list is a
// radio group of buttons (click, arrows, a second press clears a nullable field) and its value is what the form
// sends; a field whose list does not fit, or that has no list, keeps its usual input. Web: oakridge's learner create
// form over the mocked records API. Native harness: northwind's visit report (mock data door).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

/** Serves `tenant`'s compiled documents with `patch` applied to its files first. */
async function serve(page: Page, tenant: string, roles: string[], patch: (files: any) => void) {
  const files: any = structuredClone(loadTenant(tenant));
  patch(files);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${tenant}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles, size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${tenant}.json`, (route) => json(route, 200, data));
}

async function open(page: Page, base: string, tenant: string, roles: string, hash: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${tenant}&roles=${roles}&client=web-1&locale=en#/${hash}`);
  return errors;
}

test('web: a short closed list is a segmented radio group; its value is what the form sends', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await serve(page, 'oakridge-tutoring', ['manager'], (f) => {
    const form = f.pages['page.learners'].layout.children.find((n: any) => n.drawer?.open_on === 'new');
    const visit = (n: any) => {
      if (n?.block === 'form@2') for (const g of n.props.layout) g.fields = g.fields.map((x: any) => (['level', 'mode', 'first_name'].includes(x) ? { field: x, widget: 'segmented' } : x));
      for (const k of ['children']) (n?.[k] ?? []).forEach(visit);
    };
    visit(form);
  });
  const bodies: any[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (route.request().method() === 'POST') {
      bodies.push(route.request().postDataJSON());
      return json(route, u.searchParams.get('dry_run') ? 200 : 201, { id: '00000000-0000-4000-8000-000000000001', version: 1 });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  const errors = await open(page, WEB, 'oakridge-tutoring', 'manager', 'page.learners?new=1');
  const level = page.getByRole('radiogroup', { name: 'Level' });
  await expect(level.getByRole('radio')).toHaveText(['primary', 'middle', 'high', 'adult']);
  await expect(level).toHaveAttribute('data-widget', 'segmented');
  await level.getByRole('radio', { name: 'middle' }).click();
  await expect(level.getByRole('radio', { name: 'middle' })).toHaveAttribute('aria-checked', 'true');
  // one tab stop; arrows move and choose, wrapping
  await expect(level.locator('[tabindex="0"]')).toHaveText('middle');
  await level.getByRole('radio', { name: 'middle' }).press('ArrowRight');
  await expect(level.getByRole('radio', { name: 'high' })).toBeFocused();
  await expect(level.getByRole('radio', { name: 'high' })).toHaveAttribute('aria-checked', 'true');
  await page.keyboard.press('End');
  await page.keyboard.press('ArrowRight');
  await expect(level.getByRole('radio', { name: 'primary' })).toHaveAttribute('aria-checked', 'true');
  // level is required: a second press keeps it
  await level.getByRole('radio', { name: 'primary' }).click();
  await expect(level.getByRole('radio', { name: 'primary' })).toHaveAttribute('aria-checked', 'true');
  await page.getByRole('radiogroup', { name: 'Mode' }).getByRole('radio', { name: 'remote' }).click();
  // a field with no closed list keeps its text box
  await expect(page.getByRole('textbox', { name: /First name/ })).toBeVisible();
  await expect.poll(() => bodies.some((b) => JSON.stringify(b).includes('"level":"primary"') && JSON.stringify(b).includes('"mode":"remote"'))).toBe(true);
  expect(errors).toEqual([]);
});

test('native: the same widget on the visit report; pressing an option checks it', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await serve(page, 'northwind-care', ['carer'], (f) => {
    const visit = (n: any) => {
      if (n?.block === 'form@2') for (const g of n.props.layout) g.fields = g.fields.map((x: any) => (x === 'mood' ? { field: 'mood', widget: 'segmented' } : x));
      for (const v of Object.values(n ?? {})) if (v && typeof v === 'object') (Array.isArray(v) ? v : [v]).forEach(visit);
    };
    visit(f.pages['page.visit']);
  });
  const errors = await open(page, NATIVE, 'northwind-care', 'carer', 'page.visit?id=v2');
  const mood = page.getByRole('radiogroup', { name: 'Mood' });
  await expect(mood).toHaveAttribute('data-testid', 'segmented');
  await expect(mood.getByRole('radio')).toHaveCount(3);
  await mood.getByRole('radio').nth(2).click();
  await expect(mood.getByRole('radio').nth(2)).toHaveAttribute('aria-checked', 'true');
  await expect(mood.getByRole('radio').nth(0)).toHaveAttribute('aria-checked', 'false');
  // meals has no widget: the default radio row, not the segmented one
  await expect(page.getByTestId('segmented')).toHaveCount(1);
  expect(errors).toEqual([]);
});
