// k-search-hit-details: beside a hit's name, the fields its source declares, as the server answered them for this
// reader: a state by its label, nothing for one the reader may not see.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 'l-1', last_name: 'Ash', status: 'archived', level: 'primary', created_at: '2026-11-23T12:30:00Z', _can: {} },
  { id: 'l-2', last_name: 'Birch', status: 'active', _can: {} }, // the server left the level out for this reader
];

async function open(page: Page, details: string[], locale = 'en', metaStatus = 200) {
  const files: any = structuredClone(loadTenant(TENANT));
  const query = 'q.learners.list';
  files.navigation.search = { sources: [{ id: 'learners', label: 'Learners', query, label_field: 'last_name', details, route: 'page.learners' }] };
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale, route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries }));
  const seen = { meta: false };
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity] = u.pathname.split('/').filter(Boolean);
    if (kind === 'screens') return json(route, 503, {});
    if (kind === 'meta') {
      await new Promise((done) => setTimeout(done, 400));
      seen.meta = true;
      return json(route, metaStatus, metaStatus === 200 ? meta(entity) : {});
    }
    const q = (u.searchParams.get('q') ?? '').toLowerCase();
    const items = entity === 'learner' ? ROWS.filter((r) => r.last_name.toLowerCase().includes(q)) : [];
    return json(route, 200, { items, total: items.length, can: {} });
  });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=${locale}#/page.settings`);
  await page.getByRole('button', { name: /^(Search|Rechercher)/ }).click();
  return { hits: page.getByRole('dialog').getByRole('group', { name: 'Learners' }).getByRole('option'), seen };
}

test('(search) a hit shows its details beside the name, a state by its label', async ({ page }) => {
  const { hits, seen } = await open(page, ['status', 'level']);
  await expect(hits).toHaveText(['Ash Archived · primary', 'Birch Active']);
  expect(seen.meta, 'NO CODE BEFORE ITS LABEL').toBe(true);
  // the details are read, not searched
  await page.getByRole('dialog').getByRole('combobox').fill('ash');
  await expect(hits).toHaveText(['Ash Archived · primary']);
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/#\/page\.learners\?id=l-1$/);
});

test('(search) a date among the details reads in the language of the reader', async ({ page }) => {
  const { hits } = await open(page, ['created_at'], 'fr');
  await expect(hits).toHaveText([/^Ash .*23 nov\. 2026/, 'Birch']);
});

test('(search) with its labels refused, a hit shows its name alone, never a code', async ({ page }) => {
  const { hits, seen } = await open(page, ['status', 'level'], 'en', 403);
  await expect(hits).toHaveText(['Ash', 'Birch']);
  expect(seen.meta).toBe(true);
});
