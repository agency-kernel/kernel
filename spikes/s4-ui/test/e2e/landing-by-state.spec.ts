// fx-scr-landing: a person whose sign-up is not done opens the app on the page their agency names for that state
// (`GET /v1/me/landing`), on web and native; an address they followed is never replaced, and without an answer the home
// is the compiled one.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ANA = { id: 'l1', first_name: 'Ana', last_name: 'Martin', status: 'archived', version: 1, _can: { reactivate: true } };
type State = { page: string | null | 'offline'; slowMs?: number };

async function open(page: Page, state: State, base = WEB, hash = '') {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.sign_up'] = {
    format: 'page/1',
    id: 'page.sign_up',
    title: 'Finish signing up',
    layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'todo', block: 'notice@1', props: { label: 'Two steps are left' } }, { type: 'block', id: 'people', block: 'table@1', props: { query: 'q.learners.list', columns: [{ field: 'last_name' }], row_actions: [{ command: 'learner.reactivate', args: { id: 'row.id' }, label: 'Last step' }] } }] },
  };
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
  let asked = 0;
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'me' && entity === 'landing') {
      asked++;
      // slow once the last step is done: an opening is answered at once
      if (state.slowMs && state.page === null) await new Promise((ok) => setTimeout(ok, state.slowMs));
      return state.page === 'offline' ? route.abort() : json(route, 200, { state: state.page ? 'pre_registered' : 'member', page: state.page });
    }
    // the step that ends the sign-up
    if (route.request().method() === 'POST' && kind === 'records') {
      state.page = null;
      return json(route, 200, { ...ANA, version: 2 });
    }
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: [ANA], total: 1, can: {} });
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en${hash}`);
  return { asked: () => asked };
}
const todo = (page: Page) => page.getByText('Two steps are left');

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`landing ${name}: the home opens on the page of the person's state, and on the home once it ended`, async ({ page }) => {
    const state: State = { page: 'page.sign_up' };
    await open(page, state, base);
    await expect(todo(page), 'THE HOME IS NOT THE PAGE OF THE STATE').toBeVisible();
    // without network: the page last answered for this person
    state.page = 'offline';
    await page.reload();
    await expect(todo(page), 'WITHOUT NETWORK THE LANDING PAGE IS LOST').toBeVisible();
    state.page = null;
    await page.reload();
    await expect(page.locator('[data-node], [data-testid]').first()).toBeVisible();
    await expect(todo(page), 'THE STATE ENDED AND ITS PAGE STAYS').toHaveCount(0);
  });

  test(`landing ${name}: the step that ends the sign-up opens the home by itself`, async ({ page }) => {
    await open(page, { page: 'page.sign_up' }, base);
    await page.getByRole('button', { name: /Last step/ }).click();
    await expect(todo(page), 'THE SIGN-UP IS DONE AND THE HOME STAYS ON IT').toHaveCount(0);
    await expect(page.getByText('Something went wrong')).toHaveCount(0);
  });

  test(`landing ${name}: it goes on to the home however late the answer to the last step comes`, async ({ page }) => {
    await open(page, { page: 'page.sign_up', slowMs: 2500 }, base);
    await page.getByRole('button', { name: /Last step/ }).click();
    await expect(todo(page), 'A SLOW ANSWER LEAVES THE PERSON ON A SIGN-UP THAT IS DONE').toHaveCount(0, { timeout: 10_000 });
  });

  test(`landing ${name}: an address somebody followed is never replaced`, async ({ page }) => {
    const s = await open(page, { page: 'page.sign_up' }, base, '#/page.learners');
    await expect(page.getByText('Martin').first()).toBeVisible();
    await expect(todo(page), 'A LINK FOLLOWED IS REPLACED BY THE LANDING PAGE').toHaveCount(0);
    expect(s.asked(), 'asked for the home only').toBe(0);
  });
}
