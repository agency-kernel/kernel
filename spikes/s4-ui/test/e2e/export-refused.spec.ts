// G-PCW-38: the page checks the export's answer. A refused export (a column the server does not export, no access, a
// lost connection) shows why on the list and saves nothing: its body is an error, not the file. The next export that
// works takes the message away. The learners page, the records API mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

/** The learners page; each export is answered by the next of `answers`. */
async function open(page: Page, locale: string, answers: ((route: Route) => Promise<void>)[], edit: (files: any) => void = () => {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  edit(files);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale, route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, { ...meta(entity), messages: { 'reason.field.unknown': 'Unknown field: {field}' } }) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && id === 'export.csv') return answers.shift()!(route);
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: [{ id: 'l-1', last_name: 'Wei', first_name: 'Sam', level: 'middle', mode: 'remote', status: 'active', _can: {} }], total: 1, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.clock.setFixedTime(new Date(2027, 0, 4, 12));
  const saved: string[] = [];
  page.on('download', (d) => saved.push(d.suggestedFilename()));
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=${locale}#/page.learners`);
  return { saved, list: page.locator('[data-node="list"]') };
}
const refused = (route: Route) => json(route, 422, { code: 'field.unknown', params: { field: 'site_label' }, errors: [{ code: 'field.unknown', params: { field: 'site_label' } }] });
const file = (route: Route) => route.fulfill({ status: 200, contentType: 'text/csv', body: '"Last name"\r\n"Wei"\r\n' });

test('G-PCW-38: a refused export says why and saves no file; the next one that works saves it', async ({ page }) => {
  const { saved, list } = await open(page, 'en', [refused, file]);
  const button = list.getByRole('button', { name: 'Export CSV' });
  const alert = list.locator('[data-export-error]');
  await button.click();
  await expect(alert, 'G-PCW-38: A REFUSED EXPORT SAYS WHY').toHaveText('The file was not exported. Unknown field: site_label');
  await expect(alert).toHaveRole('alert');
  // the file that works is the only one saved, so the refusal saved none before it
  const download = page.waitForEvent('download');
  await button.click();
  await download;
  await expect(alert, 'the message leaves with the next export').toHaveCount(0);
  expect(saved, 'G-PCW-38: ONLY THE FILE IS SAVED').toHaveLength(1);
  expect(saved[0], 'THE FILE IS NAMED AFTER THE LIST').toBe('Learners - 2027-01-04.csv');
});

test('G-PCW-38: an export with no answer says so, in the reader language', async ({ page }) => {
  const { saved, list } = await open(page, 'fr', [(route) => route.abort()]);
  await list.getByRole('button', { name: 'Exporter en CSV' }).click();
  await expect(list.locator('[data-export-error]'), 'G-PCW-38: NO ANSWER SAYS SO').toContainText("Le fichier n'a pas été exporté.");
  expect(saved).toEqual([]);
});

test('an exported file carries the tab its list is on, and the page of a list without a title', async ({ page }) => {
  const { saved, list } = await open(page, 'en', [file, file], (files) => {
    const kids = files.pages['page.learners'].layout.children;
    const at = kids.findIndex((n: any) => n.id === 'list');
    const [table] = kids.splice(at, 1);
    delete table.props.title;
    const items = [{ id: 'all', label: 'All' }, { id: 'active', label: 'Active', where: { field: 'status', op: 'eq', value: 'active' } }];
    kids.splice(at, 0, { type: 'tabs', id: 'states', tabs: [{ id: 'states_list', label: 'Learners', children: [table] }], presets: { target: 'list', items } });
    files.pages['page.learners'].title = 'Everyone';
  });
  const save = async () => {
    const download = page.waitForEvent('download');
    await list.getByRole('button', { name: 'Export CSV' }).click();
    await download;
  };
  await save();
  await page.getByRole('tab', { name: 'Active' }).click();
  await save();
  expect(saved, 'THE FILE CARRIES THE TAB').toEqual(['Everyone - All - 2027-01-04.csv', 'Everyone - Active - 2027-01-04.csv']);
});
